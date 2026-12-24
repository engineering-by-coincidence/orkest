//! ork run and ork consult: hand a task or a question to another model, through its own CLI.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fmt, io};

use ork_delegation::{
    Kind, Order, Policy, Record, Run, RunError, Runs, Steered, real_directory, verify_codex_log,
};
use ork_harness::{Launcher, Worker};
use ork_home::Home;
use ork_sessions::{Session, Sessions, in_main_worktree, worktree};
use serde::Serialize;

use crate::age::{age, until};
use crate::cli::Request;
use crate::commands::{home, quota, running, text};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::herdr;
use crate::output::{self, Format};
use crate::texts;

#[derive(Serialize)]
struct Report {
    #[serde(flatten)]
    record: Record,
    answer: Option<String>,
}

struct Prepared {
    launcher: Launcher,
    run: Run,
    task: String,
    prompt: String,
    caller: Option<Session>,
    credit_note: Option<String>,
}

/// Lets a worker do what is requested, and shows its answer. False if there is none.
pub(crate) fn run(
    kind: Kind,
    request: &Request,
    web: bool,
    format: Format,
    environment: &Environment,
) -> Result<bool, Error> {
    if environment.is_worker {
        return Err(Error::IsWorker);
    }
    let home = home(environment)?;
    let runs = Runs::new(home.root());
    let program = &environment.program;
    let mut prepared = prepare(kind, request, web, &home, &runs, environment)?;
    herdr::spawn_worker(
        &home,
        &prepared.run.record,
        prepared.caller.as_ref(),
        &prepared.task,
        environment,
    );
    output::note(&introduction(&prepared.run.record, program));
    if let Some(note) = &prepared.credit_note {
        output::note(note);
    }
    if kind == Kind::Consult
        && prepared.launcher.worker == Worker::Antigravity
        && !prepared.run.record.order.web
    {
        output::note("antigravity cannot switch web search off; this model may search");
    }
    let answer = prepared.run.work(
        &prepared.launcher,
        &prepared.prompt,
        texts::AFTER_REFUSAL,
        request.limit,
    );
    let report = Report {
        answer: answer.map_err(|error| failure(error, &runs, program))?,
        record: prepared.run.record.clone(),
    };
    // Claude Code takes its usual effort when it does not know the one that it gets, and only says so on
    // its standard error. Codex writes something there in most runs.
    if prepared.launcher.worker == Worker::ClaudeCode
        && report.answer.is_some()
        && let Some(warning) = prepared.run.complaint()
    {
        output::note(&warning);
    }
    if report.answer.is_some() || matches!(format, Format::Json) {
        output::emit(&report, format)?;
    }
    output::note(&conclusion(&report.record, program));
    Ok(report.answer.is_some())
}

fn prepare(
    kind: Kind,
    request: &Request,
    web: bool,
    home: &Home,
    runs: &Runs,
    environment: &Environment,
) -> Result<Prepared, Error> {
    let task = text(&request.text)?;
    if task.is_empty() {
        return Err(Error::NoText);
    }
    let (launcher, mut order) = match request.after {
        Some(id) => resume(id, runs, environment)?,
        None => begin(kind, request, environment)?,
    };
    let continues_same = order.after.is_some() && order.kind == kind;
    order.kind = kind;
    order.web = kind == Kind::Consult && web;
    let caller = running(&Sessions::new(home.root()), environment);
    order.caller = caller.as_ref().map(|own| own.name.clone());
    order.directory = real_directory(&order.directory)
        .map_err(|error| Error::NoDirectory(order.directory.clone(), error))?;
    let (allows_credits, policy_file) = check_policy(&order, environment)?;
    let program = &environment.program;
    let fail = |error| failure(error, runs, program);
    if kind == Kind::Run
        && let Some((id, root)) = runs.active_in_worktree(&order.directory, worktree)
    {
        return Err(fail(RunError::SameWorktree(id, root)));
    }
    let (credit_note, allowance_for) = check_allowance(
        &launcher, &order, allows_credits, &policy_file, home, environment,
    )?;
    let codex_watch = watched_codex_home(&launcher, &order, allows_credits, environment);
    if allowance_for.is_none()
        && let Some(ref codex_home) = codex_watch
        && let Err(error) = verify_codex_log(codex_home, order.session.as_deref())
    {
        let reason = format!(
            "could not read the quota on the account of {}, and cannot watch its session log: {error}",
            order.account
        );
        return Err(Error::AllowanceUsedUp(reason));
    }
    let mut run = runs
        .begin(order, environment::now().as_secs(), worktree)
        .map_err(fail)?;
    let files = (kind == Kind::Run && !continues_same)
        .then(|| {
            ork_worktree::populate(
                &run.record.order.directory,
                environment.find("git").as_deref(),
            )
        })
        .as_ref()
        .and_then(texts::copied_files);
    // One that goes on with the same kind of work knows the rules.
    let prompt = if continues_same {
        task.clone()
    } else {
        texts::order(kind, files.as_deref(), &task, program)
    };
    run.set_prompt(&prompt)
        .map_err(RunError::Start)
        .map_err(fail)?;
    if let Some(codex_home) = codex_watch {
        run.stop_on_credits(&codex_home, allowance_for);
    }
    Ok(Prepared {
        launcher,
        run,
        task,
        prompt,
        caller,
        credit_note,
    })
}

/// Shows what a worker does until it has ended. False if there is no answer.
pub(crate) fn follow(id: u32, format: Format, environment: &Environment) -> Result<bool, Error> {
    let runs = Runs::new(home(environment)?.root());
    let find = || {
        let record = runs.find(id);
        record.map_err(|error| failure(error, &runs, &environment.program))
    };
    find()?;
    let mut shown = Ok(());
    let mut follower = output::Follower::new();
    let looked = runs.follow(id, |news| {
        if matches!(format, Format::Text) {
            shown = follower.passage(news);
        }
        shown.is_ok()
    });
    looked.map_err(Error::Look)?;
    shown?;
    let report = Report {
        record: find()?,
        answer: runs.answer(id),
    };
    if matches!(format, Format::Json) {
        output::emit(&report, format)?;
    }
    output::note(&conclusion(&report.record, &environment.program));
    Ok(report.answer.is_some())
}

/// Tells a worker something while it works.
pub(crate) fn steer(id: u32, words: &[String], environment: &Environment) -> Result<(), Error> {
    if environment.is_worker {
        return Err(Error::IsWorker);
    }
    let runs = Runs::new(home(environment)?.root());
    let text = text(words)?;
    if text.is_empty() {
        return Err(Error::NoText);
    }
    let steered = runs
        .steer(id, &texts::addition(&text))
        .map_err(|error| failure(error, &runs, &environment.program))?;
    let note = match steered {
        Steered::Arrived => format!("run {id} was interrupted, and goes on with that"),
        Steered::Interrupting => {
            format!("run {id}: the agent is being interrupted, and gets this when it goes on")
        }
    };
    output::note(&note);
    Ok(())
}

/// Refuses what the user does not allow to be used there, and reports whether policy allows
/// spending bought credits.
fn check_policy(order: &Order, environment: &Environment) -> Result<(bool, PathBuf), Error> {
    let user_home = environment.user_home.as_deref();
    let user_home = user_home.ok_or_else(|| io::Error::other("HOME is not an absolute path"));
    let policy = user_home.and_then(Policy::read).map_err(Error::Policy)?;
    let file = policy.file().to_path_buf();
    if policy.exists()
        && let Some(worktree) = ork_sessions::broken_worktree(&order.directory)
    {
        return Err(Error::BrokenWorktree {
            worktree,
            policy: file,
        });
    }
    // A worktree can be anywhere, and still belongs to its repository.
    let places = [&*order.directory, &in_main_worktree(&order.directory)];
    let allows_credits = policy.check(order, &places).map_err(Error::NotAllowed)?;
    Ok((allows_credits, file))
}

/// Checks the account's allowance before starting a worker. Returns a one-line note when going on
/// spends bought credits that the policy allows, and whether a reading from the last hour had
/// allowance left in every matching limit.
fn check_allowance(
    launcher: &Launcher,
    order: &Order,
    allows_credits: bool,
    policy_file: &Path,
    home: &Home,
    environment: &Environment,
) -> Result<(Option<String>, Option<Duration>), Error> {
    let Some(reading) =
        quota::reading_for(launcher.worker, launcher, &order.account, home, environment)
    else {
        return Ok((None, None));
    };
    let now = environment::now().as_secs();
    let allowance_for = reading
        .allowance_left_for(&order.model, now, 3600)
        .map(Duration::from_secs);
    let Some(exhausted) = reading.used_up(&order.model, now) else {
        return Ok((None, allowance_for));
    };
    if exhausted.has_credits && allows_credits {
        let note = format!(
            "the {} allowance on the account of {} is used up; spending bought credits as allowed \
             by policy",
            exhausted.window, order.account
        );
        return Ok((Some(note), None));
    }
    let reset = exhausted
        .resets
        .filter(|time| *time > now)
        .map_or_else(String::new, |time| {
            format!(", and resets in {}", until(time - now))
        });
    let reason = if exhausted.has_credits {
        format!(
            "the {} allowance on the account of {} is used up{reset}; going on would spend its \
             bought credits\nonly the user allows that, with \"credits\": true in {}",
            exhausted.window,
            order.account,
            policy_file.display()
        )
    } else {
        format!(
            "the {} allowance on the account of {} is used up{reset}",
            exhausted.window, order.account
        )
    };
    Err(Error::AllowanceUsedUp(reason))
}

fn watched_codex_home(
    launcher: &Launcher,
    order: &Order,
    allows_credits: bool,
    environment: &Environment,
) -> Option<PathBuf> {
    let vars = Worker::Codex.account_variables();
    if launcher.worker != Worker::Codex || allows_credits || vars.contains(&order.account.as_str())
    {
        return None;
    }
    let usual = || {
        environment
            .user_home
            .as_ref()
            .map(|h| h.join(Worker::Codex.usual_home()))
    };
    launcher.home.clone().or_else(usual)
}

fn check_model(worker: Worker, model: &str) -> Result<(), Error> {
    if worker == Worker::OpenCode
        && let Some(native) = Worker::native_for(model)
    {
        return Err(Error::NativeHarness {
            model: model.to_owned(),
            worker: native,
        });
    }
    Ok(())
}

/// What went wrong with a run, and what helps instead.
fn failure(error: RunError, runs: &Runs, program: &str) -> Error {
    let way_out = match &error {
        RunError::GoesOn(id) => Some(format!(
            "to tell it something: {program} run steer {id} '...'"
        )),
        RunError::SameWorktree(id, _) => Some(format!(
            "wait for it with {program} run follow {id}, or use another worktree"
        )),
        RunError::HasEnded(id) | RunError::Failed(id, _) => {
            let record = runs.find(*id).ok();
            record.and_then(|record| next(&record, program))
        }
        _ => None,
    };
    Error::Delegation(error, way_out)
}

/// Who gets something new to do, and where.
fn begin(
    kind: Kind,
    request: &Request,
    environment: &Environment,
) -> Result<(Launcher, Order), Error> {
    let worker = request.harness.unwrap_or(Worker::ClaudeCode);
    let model = request.model.clone().unwrap_or_default();
    check_model(worker, &model)?;
    let launcher = launcher(worker, environment)?;
    let here = environment.directory.clone().unwrap_or_default();
    let order = Order {
        kind,
        harness: worker.name().to_owned(),
        model,
        effort: request.effort.clone(),
        directory: request
            .directory
            .as_ref()
            .map_or_else(|| here.clone(), |it| here.join(it)),
        home: launcher.home.clone(),
        account: environment.account(&launcher),
        caller: None,
        after: None,
        session: None,
        web: false,
    };
    Ok((launcher, order))
}

/// Who goes on with an earlier run. That is the same session, so it has to be the same home.
fn resume(id: u32, runs: &Runs, environment: &Environment) -> Result<(Launcher, Order), Error> {
    let order = runs.resume(id);
    let order = order.map_err(|error| failure(error, runs, &environment.program))?;
    let worker = Worker::from_name(&order.harness);
    let worker = worker.ok_or(Error::Delegation(RunError::Unknown(id), None))?;
    check_model(worker, &order.model)?;
    let mut launcher = launcher(worker, environment)?;
    launcher.home.clone_from(&order.home);
    let account = environment.account(&launcher);
    if account != order.account {
        let error = RunError::OtherAccount(id, order.account, account);
        return Err(Error::Delegation(error, None));
    }
    Ok((launcher, order))
}

fn launcher(worker: Worker, environment: &Environment) -> Result<Launcher, Error> {
    let launcher = environment.launcher(worker);
    launcher.ok_or_else(|| Error::NoWorker(vec![worker.program()]))
}

fn introduction(record: &Record, program: &str) -> String {
    let Record { id, order, .. } = record;
    let effort = order.effort.as_ref();
    let effort = effort.map_or_else(String::new, |effort| format!(" with effort {effort}"));
    let what = format!(
        "run {id}: {} {}{effort}, on the account of {}, in {}",
        order.harness,
        order.model,
        order.account,
        order.directory.display()
    );
    match order.kind {
        Kind::Consult => what,
        Kind::Run => format!(
            "{what}\nto watch it: {program} run follow {id}\nto tell it something: {program} run steer \
             {id} '...'"
        ),
    }
}

fn conclusion(record: &Record, program: &str) -> String {
    let id = record.id;
    let outcome = match (record.seconds.map(age), &record.failure) {
        (Some(time), None) => format!("run {id} ended after {time}"),
        (Some(time), Some(reason)) => format!("error: run {id} failed after {time}: {reason}"),
        (None, _) => format!("error: run {id} was stopped from outside"),
    };
    let next = next(record, program).map(|next| format!("\n{next}"));
    outcome + &next.unwrap_or_default()
}

/// How to go on with a run, if that is possible.
fn next(record: &Record, program: &str) -> Option<String> {
    record.order.session.as_ref()?;
    let command = match record.order.kind {
        Kind::Consult => "consult",
        Kind::Run => "run",
    };
    let id = record.id;
    Some(format!(
        "to go on with it: {program} {command} --after {id} '...'"
    ))
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answer = self.answer.as_deref().unwrap_or_default();
        formatter.write_str(answer.trim())
    }
}
