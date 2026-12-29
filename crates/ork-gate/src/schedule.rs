//! Only the primary can invite a focused check. Every new primary drains the previous
//! check before publishing its name, so neither finishing order can admit a third job.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::history::{Measurement, Ticket};
use crate::policy::{Policy, conflict};
use crate::{Gate, Holder, Plan, Sample, Turn, read, sign, taken};

struct Request<'a> {
    holder: &'a Holder,
    plan: Plan,
    worktree: fn(&Path) -> PathBuf,
    sample: fn() -> Result<Sample, &'static str>,
}

impl Gate {
    pub fn enter(
        &self,
        holder: &Holder,
        plan: impl Into<Plan>,
        worktree: fn(&Path) -> PathBuf,
        sample: fn() -> Result<Sample, &'static str>,
        waiting: impl FnOnce(Option<Holder>),
    ) -> io::Result<Turn> {
        self.admit(
            &Request {
                holder,
                plan: plan.into(),
                worktree,
                sample,
            },
            waiting,
        )
    }

    fn admit(
        &self,
        request: &Request<'_>,
        waiting: impl FnOnce(Option<Holder>),
    ) -> io::Result<Turn> {
        let start = Instant::now();
        let mut measurement = Measurement {
            gate: self.clone(),
            policy: request.plan.policy(),
            wait: Duration::ZERO,
            joined: false,
            reason: None,
            sample: None,
        };
        let mut ticket = None;
        let mut callback = Some(waiting);
        let mut queue = |reason, blocker| {
            if let Some(notify) = callback.take() {
                ticket = Ticket::new(self, request.holder, reason).ok();
                notify(blocker);
            } else if let Some(ticket) = &mut ticket {
                ticket.update(reason);
            }
            reason
        };
        let mut lock = self.open("lock")?;
        while !try_take(&lock)? {
            request.plan.waiting(self, start)?;
            let primary = read(&mut lock);
            let reason = match self.join(request, primary.as_ref(), &mut measurement) {
                Ok(check) => {
                    request.plan.check(self)?;
                    measurement.joined = true;
                    return Ok(measurement.turn(start, check, None));
                }
                Err(reason) => reason,
            };
            measurement.reason = Some(queue(reason, primary));
            thread::sleep(Duration::from_millis(200));
        }
        // A read-only sandbox can still use the original lock if no second file exists.
        let _ = lock.set_len(0);
        let check = match self.open("check") {
            Ok(mut file) => {
                if !try_take(&file)? {
                    measurement.reason = Some(queue("finishing check", read(&mut file)));
                    self.drain(&file, request.plan, start)?;
                }
                Some(file)
            }
            Err(_) if !self.directory.join("check").exists() => None,
            Err(error) => return Err(error),
        };
        let sharing = if sign(&mut lock, request.holder).is_ok()
            && check.is_some()
            && request.plan.policy() != Policy::Exclusive
        {
            self.open("sharing")
                .ok()
                .filter(|file| file.try_lock().is_ok())
        } else {
            None
        };
        // The holder is now visible. Sampling must not count it twice in the queue.
        drop(ticket);
        request.plan.settle(self, start)?;
        Ok(measurement.turn(start, lock, sharing))
    }

    fn drain(&self, file: &File, plan: Plan, start: Instant) -> io::Result<()> {
        while !try_take(file)? {
            plan.waiting(self, start)?;
            thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    fn join(
        &self,
        request: &Request<'_>,
        primary: Option<&Holder>,
        measurement: &mut Measurement,
    ) -> Result<File, &'static str> {
        match request.plan.policy() {
            Policy::Exclusive => return Err("exclusive command"),
            Policy::Primary => return Err("primary slot busy"),
            Policy::Focused => {}
        }
        let primary = primary.ok_or("unknown holder")?;
        // A live lease is required. Text in a lock file can outlive its author.
        let sharing = File::open(self.directory.join("sharing")).map_err(|_| "exclusive holder")?;
        if !taken(&sharing).unwrap_or(false) {
            return Err("exclusive holder");
        }
        if let Some(reason) = conflict(
            &primary.directory, &request.holder.directory, request.worktree,
        ) {
            return Err(reason);
        }
        let mut check = self.open("check").map_err(|_| "check unavailable")?;
        if !try_take(&check).map_err(|_| "check unavailable")? {
            return Err("check slot busy");
        }
        let sample = (request.sample)()?;
        measurement.sample = Some(sample);
        if let Some(reason) = sample.pressure() {
            return Err(reason);
        }
        // The primary may have changed while we were deciding. While we hold the check
        // lock, its successor cannot sign in or start, even if the primary exits now.
        let mut lock = self.open("lock").map_err(|_| "unknown holder")?;
        if !taken(&sharing).unwrap_or(false) || read(&mut lock).as_ref() != Some(primary) {
            return Err("holder changed");
        }
        sign(&mut check, request.holder).map_err(|_| "check unavailable")?;
        Ok(check)
    }
}

fn try_take(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

impl Measurement {
    fn turn(mut self, start: Instant, lock: File, sharing: Option<File>) -> Turn {
        self.wait = start.elapsed();
        Turn {
            lock,
            sharing,
            watch: None,
            measurement: Some(self),
        }
    }
}
