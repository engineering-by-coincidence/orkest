//! A main turn hosts either its own independent peers or one capacity-checked companion.
//! The next owner drains the check lock before starting, regardless of finishing order.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::history::{Measurement, Ticket};
use crate::peers::Peer;
use crate::policy::{Policy, conflict};
use crate::{Gate, Holder, Plan, Sample, Turn, Waiting, read, sign, taken};

struct Request<'a> {
    holder: &'a Holder,
    plan: Plan,
    worktree: fn(&Path) -> PathBuf,
    sample: fn() -> Result<Sample, &'static str>,
}

enum Admission {
    Primary,
    Companion(File, Option<Peer>),
    Wait(&'static str, Option<Holder>),
}

impl Gate {
    fn claim(
        &self,
        request: &Request<'_>,
        lock: &mut File,
        start: Instant,
        measurement: &mut Measurement,
    ) -> io::Result<Admission> {
        // Ticket publication and rewrites take the exclusive history lock. Never hold
        // a reader while sampling, sleeping or notifying callers.
        let guard = self.open("history").ok();
        if request.plan != Plan::Urgent
            && let Some(file) = &guard
        {
            while matches!(
                file.try_lock_shared(),
                Err(std::fs::TryLockError::WouldBlock)
            ) {
                request.plan.waiting(self, start)?;
                thread::sleep(Duration::from_millis(10));
            }
        }
        let queue = self.queue();
        let mut earlier = queue.iter().take_while(|t| t.holder != *request.holder);
        let first = earlier.next().filter(|_| request.plan != Plan::Urgent);
        if first.is_none() && try_take(lock)? {
            return Ok(Admission::Primary);
        }
        drop(guard);
        request.plan.waiting(self, start)?;
        let primary: Option<Holder> = read(lock);
        if let Some(head) = first {
            // Never take the main slot ahead of a ticket. The companion slot has
            // its own order among checks that could join this particular holder.
            measurement.waited_behind = true;
            if primary
                .as_ref()
                .is_some_and(|p| same_harness(p, request.holder))
                || request.plan.policy() != Policy::Focused
                || !taken(lock).unwrap_or(false)
                || !primary.as_ref().is_some_and(|active| {
                    let contenders = std::iter::once(head).chain(earlier);
                    companion_turn(active, contenders, request.worktree)
                })
            {
                return Ok(Admission::Wait("earlier waiter", Some(head.holder.clone())));
            }
        }
        Ok(match self.join(request, primary.as_ref(), measurement) {
            Ok((check, peer)) => Admission::Companion(check, peer),
            Err(reason) => Admission::Wait(reason, primary),
        })
    }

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
        let mut measurement = Measurement::new(self, request);
        let mut ticket = None;
        let mut callback = Some(waiting);
        let mut queue = |reason, blocker, sample| {
            let pressure = match reason {
                "CPU busy" | "low memory" => sample,
                _ => None,
            };
            if let Some(notify) = callback.take() {
                ticket = Ticket::new(
                    self,
                    request.holder,
                    request.plan.policy(),
                    reason,
                    pressure,
                )
                .ok();
                notify(blocker);
            } else if let Some(ticket) = &mut ticket {
                ticket.update(self, reason, pressure);
            }
            reason
        };
        let mut lock = self.open("lock")?;
        loop {
            match self.claim(request, &mut lock, start, &mut measurement)? {
                Admission::Primary => break,
                Admission::Companion(check, peer) => {
                    request.plan.check(self)?;
                    measurement.joined = true;
                    measurement.same_harness = peer.is_some();
                    return Ok(measurement.turn(start, check, None, peer));
                }
                Admission::Wait(reason, blocker) => {
                    let reason = measurement.steady(reason);
                    let label = wait_label(reason, blocker.as_ref());
                    measurement.reason = Some(queue(reason, blocker, measurement.sample));
                    measurement.park(label);
                }
            }
        }
        // An empty file stands for a holder that may not write its name, and lets its commands pass.
        // Until the check lock is drained this one has no commands, so it says that instead.
        let _ = sign(&mut lock, &"finishing check");
        // A read-only sandbox can still use the original lock if no second file exists.
        let check = match self.open("check") {
            Ok(mut file) => {
                if !take_check(&file)? {
                    // Peers have a marker each. The file itself can hold the name of an old check.
                    let peer = self.peers(false).ok().and_then(|mut peers| peers.pop());
                    let blocker = peer.or_else(|| read(&mut file));
                    measurement.reason = Some(queue("finishing check", blocker, None));
                    self.drain(&file, request.plan, start, &mut measurement)?;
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
        Ok(measurement.turn(start, lock, sharing, None))
    }

    fn drain(
        &self,
        file: &File,
        plan: Plan,
        start: Instant,
        measurement: &mut Measurement,
    ) -> io::Result<()> {
        while !take_check(file)? {
            plan.waiting(self, start)?;
            measurement.park("finishing check".into());
        }
        Ok(())
    }

    fn join(
        &self,
        request: &Request<'_>,
        primary: Option<&Holder>,
        measurement: &mut Measurement,
    ) -> Result<(File, Option<Peer>), &'static str> {
        match request.plan.policy() {
            Policy::Exclusive => return Err("exclusive command"),
            Policy::Primary | Policy::Focused => {}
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
        let local = same_harness(primary, request.holder);
        // A peer's watchdog inherits this descriptor as stderr. Never permit writes.
        let mut check = if local {
            File::open(self.directory.join("check"))
        } else {
            self.open("check")
        }
        .map_err(|_| "check unavailable")?;
        if local {
            check.try_lock_shared().map_err(|_| "check slot busy")?;
        } else if !take_check(&check).map_err(|_| "check unavailable")? {
            return Err("check slot busy");
        }
        let asked = SystemTime::now();
        let sample = (request.sample)()?;
        measurement.sample = Some(sample);
        if let Some(reason) = sample.admission(request.plan.policy() == Policy::Primary) {
            return Err(reason);
        }
        let peer = local
            .then(|| self.register(request.holder, request.worktree, (asked, sample)))
            .transpose()?;
        // The primary may have changed while we were deciding. While we hold the check
        // lock, its successor cannot sign in or start, even if the primary exits now.
        let mut lock = self.open("lock").map_err(|_| "unknown holder")?;
        if !taken(&sharing).unwrap_or(false) || read(&mut lock).as_ref() != Some(primary) {
            return Err("holder changed");
        }
        if peer.is_none() {
            sign(&mut check, request.holder).map_err(|_| "check unavailable")?;
        }
        Ok((check, peer))
    }
}

fn same_harness(active: &Holder, job: &Holder) -> bool {
    active.harness.is_some() && active.harness == job.harness
}

fn try_take(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Takes the check lock for one job alone, without the name that a killed one has left in it.
fn take_check(file: &File) -> io::Result<bool> {
    let taken = try_take(file)?;
    if taken {
        let _ = file.set_len(0);
    }
    Ok(taken)
}

fn wait_label(reason: &'static str, blocker: Option<&Holder>) -> String {
    if matches!(reason, "exclusive holder" | "exclusive command")
        && let Some(cause) = blocker.and_then(|h| h.exclusion)
    {
        return format!("exclusive holder ({cause})");
    }
    reason.to_owned()
}

impl Measurement {
    fn new(gate: &Gate, request: &Request<'_>) -> Self {
        Self {
            exclusion: request.holder.exclusion,
            wait_by_reason_ms: BTreeMap::new(),
            gate: gate.clone(),
            policy: request.plan.policy(),
            wait: Duration::ZERO,
            joined: false,
            same_harness: false,
            waited_behind: false,
            reason: None,
            glimpse: None,
            sample: None,
        }
    }

    /// A holder that comes or goes is for a moment without its name or its lease. That is not why this
    /// job waits, so another reason takes the place of the last one when it is seen twice in a row.
    fn steady(&mut self, reason: &'static str) -> &'static str {
        let is_new = self.glimpse.replace(reason) != Some(reason);
        self.reason.filter(|_| is_new).unwrap_or(reason)
    }

    // Measure only time actually parked. Sampling, setup and historical rows have no attribution.
    fn park(&mut self, label: String) {
        let start = Instant::now();
        thread::sleep(Duration::from_millis(200));
        let ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        *self.wait_by_reason_ms.entry(label).or_default() += ms;
    }

    fn turn(
        mut self,
        start: Instant,
        lock: File,
        sharing: Option<File>,
        peer: Option<Peer>,
    ) -> Turn {
        self.wait = start.elapsed();
        Turn {
            peer,
            lock,
            sharing,
            watch: None,
            measurement: Some(self),
        }
    }
}

fn companion_turn<'a>(
    active: &Holder,
    earlier: impl Iterator<Item = &'a Waiting>,
    worktree: fn(&Path) -> PathBuf,
) -> bool {
    // A check of the holder's own harness joins as a peer, and only from the head of the queue.
    // Behind another ticket it cannot use the slot, so it does not keep the slot from others.
    let wants_slot = |(place, t): &(usize, &Waiting)| {
        t.policy == Some(Policy::Focused) && (*place == 0 || !same_harness(active, &t.holder))
    };
    !earlier
        .enumerate()
        .filter(wants_slot)
        .any(|(_, t)| conflict(&active.directory, &t.holder.directory, worktree).is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_seen_for_one_moment_does_not_replace_the_last_one() {
        let holder = Holder {
            directory: "/repo".into(),
            harness: None,
            exclusion: None,
            pid: 7,
            command: "cargo test".into(),
        };
        let request = Request {
            holder: &holder,
            plan: Policy::Primary.into(),
            worktree: Path::to_path_buf,
            sample: || Err("unused"),
        };
        let mut measurement = Measurement::new(&Gate::new(Path::new("/nowhere")), &request);
        let mut told = Vec::new();
        for reason in [
            "same checkout", "unknown holder", "same checkout", "low memory", "low memory",
            "exclusive holder",
        ] {
            let steady = measurement.steady(reason);
            measurement.reason = Some(steady);
            told.push(steady);
        }
        let expected = [
            "same checkout", "same checkout", "same checkout", "same checkout", "low memory",
            "low memory",
        ];
        assert_eq!(told, expected);
    }
}
