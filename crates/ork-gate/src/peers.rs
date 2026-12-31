//! The harness schedules its own independent jobs. Each holds a shared check lock so
//! an exclusive turn drains the whole group, even when the original owner exits first.
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use ork_home::create_private;

use crate::{Gate, Holder, policy::conflict, read, sign, taken};

pub(super) struct Peer {
    pub marker: File,
    path: PathBuf,
}

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Gate {
    pub(super) fn peers(&self, prune: bool) -> io::Result<Vec<Holder>> {
        let entries = match fs::read_dir(self.directory.join("peers")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut peers = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_none_or(|n| n.parse::<u32>().is_err())
            {
                continue;
            }
            let mut file = match File::open(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                other => other?,
            };
            if taken(&file)? {
                peers.push(read(&mut file).ok_or(io::ErrorKind::InvalidData)?);
            } else if prune {
                let _ = fs::remove_file(path);
            }
        }
        Ok(peers)
    }

    // Under the history writer lock, check every live peer before publishing our own marker.
    pub(super) fn register(
        &self,
        job: &Holder,
        worktree: fn(&Path) -> PathBuf,
    ) -> Result<Peer, &'static str> {
        let writer = self
            .open("history")
            .map_err(|_| "peer registry unavailable")?;
        writer.try_lock().map_err(|_| "peer registration busy")?;
        if self.queue().first().is_some_and(|t| t.holder != *job) {
            return Err("earlier waiter");
        }
        for peer in self.peers(true).map_err(|_| "unknown peer")? {
            if peer.harness != job.harness {
                return Err("another harness active");
            }
            if let Some(reason) = conflict(&peer.directory, &job.directory, worktree) {
                return Err(reason);
            }
        }
        self.publish_peer(job)
            .map_err(|_| "peer registry unavailable")
    }

    fn publish_peer(&self, job: &Holder) -> io::Result<Peer> {
        let dir = self.directory.join("peers");
        create_private(&dir)?;
        let path = dir.join(job.pid.to_string());
        let marker = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut peer = Peer { marker, path };
        sign(&mut peer.marker, job)?;
        peer.marker.try_lock()?;
        Ok(peer)
    }
}
