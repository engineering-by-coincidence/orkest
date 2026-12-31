//! ork --on: run a command with the ork of another machine.

use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::{fs, io};

use ork_delegation::{Policy, is_host};
use ork_harness::Worker;
use ork_remote::Call;
use ork_sessions::Sessions;
use serde::Deserialize;

use crate::cli::{Cli, Command, MailAction, Request, RunAction};
use crate::commands::{home, mail, own, running, text};
use crate::environment::Environment;
use crate::error::Error;
use crate::output::{self, Format};
use crate::texts::OUTSIDE;

/// Who wants a command of this machine from another one.
#[derive(Clone, Copy)]
pub(crate) struct Origin<'a> {
    /// What this machine is called there.
    pub(crate) asked_as: Option<&'a str>,
    /// The session there, and the name of its machine.
    pub(crate) asked_by: Option<&'a str>,
}

/// What the other machine is told to do.
struct Order<'a> {
    arguments: Vec<String>,
    /// The text for its standard input.
    words: Option<&'a [String]>,
    /// True when it does not end with the connection.
    goes_on: bool,
}

/// What the other machine says about a message.
#[derive(Deserialize)]
struct Sent {
    sent: Vec<mail::Receipt>,
}

impl<'a> Origin<'a> {
    /// Takes what the ork of the other machine says. A session that said it here could write in the name
    /// of another one, or of the user.
    pub(crate) fn of(cli: &'a Cli, environment: &Environment) -> Result<Self, Error> {
        let origin = Self {
            asked_as: cli.asked_as.as_deref(),
            asked_by: cli.asked_by.as_deref(),
        };
        let is_from_here = environment.is_worker || !environment.callers.is_empty();
        if origin.asked_as.is_some() && is_from_here {
            let reason = "a session cannot say that it asks from another machine";
            return Err(Error::Remote(reason.to_owned()));
        }
        // An agent reads the name of the one that asks.
        let is_plain = |letter: char| {
            letter.is_ascii_lowercase() || letter.is_ascii_digit() || "-_.".contains(letter)
        };
        let is_session = |caller: &str| {
            let parts = caller.split_once('@');
            parts.is_some_and(|(name, host)| {
                !name.is_empty() && name.chars().all(is_plain) && is_host(host)
            })
        };
        if origin.asked_as.is_none_or(is_host) && origin.asked_by.is_none_or(is_session) {
            Ok(origin)
        } else {
            let reason = "this is not how another machine says who asks";
            Err(Error::Remote(reason.to_owned()))
        }
    }

    /// How the one that asks calls the ork of this machine.
    pub(crate) fn command(self, program: &str) -> String {
        self.asked_as.map_or_else(
            || program.to_owned(),
            |host| format!("{program} --on {host}"),
        )
    }
}

/// Lets another machine run the command, if it is for one.
pub(crate) fn run(
    cli: &Cli,
    format: Format,
    environment: &Environment,
) -> Result<Option<ExitCode>, Error> {
    if let Command::Mail {
        action: MailAction::Send { quiet, to, text },
    } = &cli.command
    {
        let (to, words) = mail::send_arguments(to.as_deref(), text)?;
        let (name, at) = to
            .split_once('@')
            .map_or((to, None), |(name, at)| (name, Some(at)));
        let host = match (at, cli.on.as_deref()) {
            (Some(at), Some(on)) if at != on => {
                let reason = format!("{to} is not on {on}");
                return Err(Error::Remote(reason));
            }
            (at, on) => at.or(on),
        };
        let send = |host| send_mail(host, name, words, *quiet, format, environment);
        return host.map(send).transpose();
    }
    let Some(host) = cli.on.as_deref() else {
        return Ok(None);
    };
    if matches!(cli.command, Command::Run { pane: true, .. }) {
        let reason = "--pane works only on this machine, beside the one that asks";
        return Err(Error::Remote(reason.to_owned()));
    }
    let policy = policy(host, environment)?;
    let order = order(cli, host, &policy, environment)?;
    let ssh = ssh(environment)?;
    let input = order.words.map(text).transpose()?;
    if input.as_deref() == Some("") {
        return Err(Error::NoText);
    }
    let call = Call {
        ssh: &ssh,
        host,
        arguments: &order.arguments,
        input: input.as_deref(),
        without: environment.session_variables(),
    };
    let code = call.forward();
    let code = code.map_err(|error| Error::Run("ssh".to_owned(), error))?;
    if code == ork_remote::NO_CONNECTION && order.goes_on {
        let program = &environment.program;
        output::note(&format!(
            "if this had begun, it goes on there: {program} --on {host} status"
        ));
    }
    check(code, host)?;
    Ok(Some(ExitCode::from(code)))
}

/// Refuses what only a missing connection or another ork ends with.
fn check(code: u8, host: &str) -> Result<(), Error> {
    let reason = match code {
        ork_remote::NO_CONNECTION => format!(
            "no connection to {host}, or it broke off\nssh has to work without a question there: with a \
             known host key, and a key that asks for nothing\n{OUTSIDE}"
        ),
        ork_remote::NOT_FOUND => {
            format!("{host} has no `ork` in ~/.local/bin or on the PATH of a login shell")
        }
        // This one has understood the same command.
        2 => format!("the `ork` on {host} is another version; both machines need the same"),
        _ => return Ok(()),
    };
    Err(Error::Remote(reason))
}

/// What the user says about other machines, if they allow this one.
fn policy(host: &str, environment: &Environment) -> Result<Policy, Error> {
    let user_home = environment.user_home.as_deref();
    let user_home = user_home.ok_or_else(|| io::Error::other("HOME is not an absolute path"));
    let policy = user_home.and_then(Policy::read).map_err(Error::Policy)?;
    policy.check_host(host).map_err(Error::NotAllowed)?;
    Ok(policy)
}

fn ssh(environment: &Environment) -> Result<PathBuf, Error> {
    let ssh = environment.find("ssh");
    ssh.ok_or_else(|| Error::NoWorker(vec!["ssh"]))
}

fn order<'a>(
    cli: &'a Cli,
    host: &str,
    policy: &Policy,
    environment: &Environment,
) -> Result<Order<'a>, Error> {
    let mut order = Order {
        arguments: Vec::new(),
        words: None,
        goes_on: false,
    };
    order.flag("--json", cli.json);
    match &cli.command {
        Command::Status => order.add("status"),
        Command::Gate(options) if options.handoff => {
            order.add("gate");
            order.add("--handoff");
        }
        Command::Quota {
            refresh, cached, ..
        } => {
            order.add("quota");
            order.flag("--refresh", *refresh);
            order.flag("--cached", *cached);
        }
        Command::Models { harness } => {
            order.add("models");
            if let Some(harness) = harness {
                order.add(harness.name());
            }
        }
        Command::Consult { web, request } => {
            order.delegate("consult", request, host, policy, environment)?;
            order.flag("--web", *web);
        }
        Command::Run {
            action: None,
            request: Some(request),
            ..
        } => order.delegate("run", request, host, policy, environment)?,
        Command::Run {
            action: Some(action),
            ..
        } => {
            order.option("--asked-as", Some(host));
            order.add("run");
            match action {
                RunAction::Follow { id, .. } => {
                    order.add("follow");
                    order.add(&id.to_string());
                }
                RunAction::Steer { id, text } if !environment.is_worker => {
                    order.add("steer");
                    order.add(&id.to_string());
                    order.words = Some(text);
                }
                RunAction::Steer { .. } => return Err(Error::IsWorker),
            }
        }
        _ => {
            let reason = "this command works only on this machine";
            return Err(Error::Remote(reason.to_owned()));
        }
    }
    if order.words.is_some() {
        order.add("-");
    }
    Ok(order)
}

impl<'a> Order<'a> {
    fn add(&mut self, argument: &str) {
        self.arguments.push(argument.to_owned());
    }

    fn flag(&mut self, name: &str, is_on: bool) {
        if is_on {
            self.add(name);
        }
    }

    fn option(&mut self, name: &str, value: Option<&str>) {
        if let Some(value) = value {
            self.arguments.push(format!("{name}={value}"));
        }
    }

    /// Tells the other machine to hand something to a model there.
    fn delegate(
        &mut self,
        command: &str,
        request: &'a Request,
        host: &str,
        policy: &Policy,
        environment: &Environment,
    ) -> Result<(), Error> {
        if environment.is_worker {
            return Err(Error::IsWorker);
        }
        let sessions = Sessions::new(home(environment)?.root());
        let caller = running(&sessions, environment);
        let caller = caller.and_then(|own| address(&own.name, environment));
        self.option("--asked-as", Some(host));
        self.option("--asked-by", caller.as_deref());
        self.add(command);
        self.option("--harness", request.harness.map(Worker::name));
        self.option("--model", request.model.as_deref());
        self.option("--effort", request.effort.as_deref());
        if let Some(id) = request.after {
            self.option("--after", Some(&id.to_string()));
        } else {
            let given = request.directory.as_deref();
            let directory = directory(given, host, policy, environment)?;
            self.option("--in", Some(&directory));
        }
        self.option("--limit", Some(&format!("{}s", request.limit.as_secs())));
        self.words = Some(&request.text);
        self.goes_on = true;
        Ok(())
    }
}

/// What a session here is called on another machine, if this one has a name that ssh could use.
fn address(name: &str, environment: &Environment) -> Option<String> {
    let machine = &environment.machine;
    is_host(machine).then(|| format!("{name}@{machine}"))
}

/// The directory as the other machine has to look for it: where the user says that it is there, or else
/// at the same place below the home, where a command begins. Every other path stays as it was written:
/// where a link leads here says nothing about the other machine.
fn directory(
    given: Option<&Path>,
    host: &str,
    policy: &Policy,
    environment: &Environment,
) -> Result<String, Error> {
    let here = environment.directory.clone().unwrap_or_default();
    let path = without_dots(&given.map_or_else(|| here.clone(), |it| here.join(it)));
    if path.is_relative() {
        let error = io::ErrorKind::InvalidFilename.into();
        return Err(Error::NoDirectory(path, error));
    }
    let written = environment.user_home.clone();
    let real = written.as_ref().and_then(|it| fs::canonicalize(it).ok());
    let mut homes = written.iter().chain(&real);
    let there = policy.place(host, &path).unwrap_or_else(|| {
        let below = homes.find_map(|home| path.strip_prefix(home).ok());
        below.unwrap_or(&path).to_path_buf()
    });
    match there.to_str() {
        Some("") => Ok(".".to_owned()),
        Some(name) => Ok(name.to_owned()),
        None => {
            let error = io::ErrorKind::InvalidFilename.into();
            Err(Error::NoDirectory(path, error))
        }
    }
}

fn without_dots(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

fn send_mail(
    host: &str,
    name: &str,
    words: &[String],
    is_quiet: bool,
    format: Format,
    environment: &Environment,
) -> Result<ExitCode, Error> {
    if name.eq_ignore_ascii_case(mail::PROJECT) {
        let reason = "a message to a project stays on this machine; send it to a session there";
        return Err(Error::Remote(reason.to_owned()));
    }
    policy(host, environment)?;
    let mut order = Order {
        arguments: Vec::new(),
        words: Some(words),
        goes_on: false,
    };
    order.add("--json");
    order.option("--asked-as", Some(host));
    order.option("--asked-by", sender(environment)?.as_deref());
    order.add("mail");
    order.add("send");
    order.flag("--quiet", is_quiet);
    order.option("--to", Some(name));
    order.add("-");
    let call = Call {
        ssh: &ssh(environment)?,
        host,
        arguments: &order.arguments,
        input: Some(&text(words)?),
        without: environment.session_variables(),
    };
    let answer = call.collect();
    let answer = answer.map_err(|error| Error::Run("ssh".to_owned(), error))?;
    let complaint = String::from_utf8_lossy(&answer.stderr);
    let complaint = complaint.trim();
    if let Err(error) = check(answer.code, host) {
        output::note(complaint);
        return Err(error);
    }
    if answer.code != 0 {
        let reason = complaint.strip_prefix("error: ").unwrap_or(complaint);
        return Err(Error::Remote(format!("{host}: {reason}")));
    }
    let Sent { mut sent } = serde_json::from_slice(&answer.stdout).map_err(|error| {
        let reason =
            format!("{host} has taken the message, but its answer makes no sense: {error}");
        Error::Remote(reason)
    })?;
    for receipt in &mut sent {
        receipt.to = format!("{}@{host}", receipt.to);
    }
    output::emit(&mail::Report::Sent { sent }, format)?;
    Ok(ExitCode::SUCCESS)
}

/// The session that sends a message, as the other machine can answer it. None if it is the user.
fn sender(environment: &Environment) -> Result<Option<String>, Error> {
    if !environment.is_worker && environment.session_variables().is_empty() {
        return Ok(None);
    }
    let own = own(&Sessions::new(home(environment)?.root()), environment)?;
    let address = address(&own.name, environment).ok_or_else(|| {
        let machine = &environment.machine;
        Error::Remote(format!(
            "nobody could answer: `{machine}`, the name of this machine, is none for ssh"
        ))
    })?;
    Ok(Some(address))
}
