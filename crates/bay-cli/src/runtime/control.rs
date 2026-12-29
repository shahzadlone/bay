use super::{Run, terminal};
use crate::{
    Error, Result,
    clients::{Pending, Shell},
};
use std::{
    io::Write,
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::{Duration, Instant},
};
use uuid::Uuid;

fn require_writer(current: Option<&UnixStream>, request: &UnixStream) -> Result<()> {
    use rustix::net::sockopt::socket_peercred;
    let attached = current.ok_or_else(|| Error::Refused("terminal is detached".into()))?;
    require!(
        socket_peercred(attached)?.pid == socket_peercred(request)?.pid,
        "only the current writer can decide"
    );
    Ok(())
}

fn timer_remaining(minutes: u64, cleanup: bool, last: Instant) -> Option<u64> {
    (minutes > 0 && !cleanup).then(|| (minutes * 60).saturating_sub(last.elapsed().as_secs()))
}

#[test]
fn cleanup_suspends_even_an_overdue_checkpoint_timer() {
    let due = Instant::now() - Duration::from_secs(61);
    assert_eq!(timer_remaining(1, false, due), Some(0));
    assert_eq!(timer_remaining(1, true, due), None);
    assert_eq!(timer_remaining(0, false, due), None);
}

impl Run<'_> {
    // A client may leave while the request line is arriving. Reject the
    // stale review without pumping, consuming or discarding writer input.
    fn review_current(&self, digest: &str) -> Result<bool> {
        Ok(digest == self.shell_review()? && self.clients_current()?)
    }

    pub(super) fn clients_current(&self) -> Result<bool> {
        for viewer in &self.watchers {
            if terminal::ready(viewer.as_raw_fd(), -1, 0)?.0 {
                return Ok(false);
            }
        }
        if let Some(pending) = &self.pending {
            if Instant::now() >= pending.until
                || terminal::ready(pending.socket.as_raw_fd(), -1, 0)?.0
            {
                return Ok(false);
            }
        }
        // The client can remain connected after the PTY hangs up.
        // POLLHUP is reported even when trailing output is still queued.
        let clients = self
            .writer
            .iter()
            .chain(self.shells.iter().filter_map(|s| s.stream.as_ref()))
            .map(AsRawFd::as_raw_fd);
        let terminals = self
            .job
            .iter()
            .map(|(master, _)| master.as_raw_fd())
            .chain(self.shells.iter().map(|shell| shell.master.as_raw_fd()));
        for fd in clients.chain(terminals) {
            let mut poll = [libc::pollfd {
                fd,
                events: libc::POLLRDHUP,
                revents: 0,
            }];
            terminal::wait(&mut poll, 0)?;
            if poll[0].revents != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn shell_review(&self) -> Result<String> {
        crate::actions::review_id(
            &self.cfg,
            "shell-rejoin",
            (self.scope.epoch, self.census()?.revision),
        )
    }

    pub(super) fn watch(&mut self, s: &mut UnixStream) -> Result<()> {
        require!(
            self.job.is_some() && self.watchers.len() < super::MAX_VIEWERS,
            "terminal unavailable or viewer limit reached"
        );
        writeln!(s, "attached {}", Uuid::new_v4())?;
        self.screen.repaint(s)?;
        self.watchers.push(s.try_clone()?);
        // A replacement viewer can leave the count unchanged between reviews.
        self.admissions += 1;
        Ok(())
    }
    pub(super) fn writer(&mut self, s: &mut UnixStream) -> Result<()> {
        let token = Uuid::new_v4();
        let socket = s.try_clone()?;
        let hold = self.after_exit == crate::config::OnExit::HoldOutput;
        let mode = if hold { " hold" } else { "" };
        if let Some(name) = &self.primary_name {
            writeln!(s, "attached {token}{mode} preset={name}")?;
        } else {
            writeln!(s, "attached {token}{mode}")?;
        }
        let outcome = hold.then(|| terminal::Outcome::offer(s)).transpose()?;
        self.screen.repaint(s)?;
        self.held_result = outcome;
        self.writer = Some(socket);
        self.writer_follow = self.after_exit == crate::config::OnExit::Shell;
        self.lease = token;
        Ok(())
    }
    pub(super) fn control(
        &mut self,
        s: &mut UnixStream,
        op: &str,
        ticket: Option<Uuid>,
    ) -> Result<bool> {
        let (choice, rest) = op
            .split_once(' ')
            .ok_or_else(|| Error::Refused("unknown terminal action".into()))?;
        let (token, answer) = rest.split_once(' ').unwrap_or((rest, ""));
        let id =
            Uuid::parse_str(token).map_err(|_| Error::Refused("invalid client request".into()))?;
        if choice == "primary" {
            require!(
                answer == crate::config::digest(&self.cfg)?,
                "Workspace changed; recheck bay terminals"
            );
            require!(
                self.job.is_some() && id == self.primary_launch,
                "Primary ended or changed; recheck bay terminals"
            );
            require!(
                self.writer.is_none(),
                "Primary already controlled; use bay watch or bay open"
            );
            super::require_custody(self.ws)?;
            if self.cfg.checkpoints.open() {
                self.capture("reattach", None)?;
            }
            self.writer(s)?;
            // Only this lease declines the follow-up. A subsequent Open or
            // handoff on the same terminal uses the entry's normal policy.
            self.writer_follow = false;
            return Ok(false);
        }
        if choice == "follow" {
            let offer = self
                .follow_offer
                .as_ref()
                .filter(|offer| self.lease == id && Instant::now() < offer.until);
            let Some(offer) = offer else {
                writeln!(s, "done")?;
                return Ok(false);
            };
            require_writer(Some(&offer.writer), s)?;
            self.follow_offer = None;
            super::require_custody(self.ws)?;
            super::require_routes(&self.cfg, self.broker.as_ref())?;
            self.check_primary(self.cfg.entry_for(self.primary_name.as_deref()), true)?;
            if self.cfg.checkpoints.open() {
                self.capture("open", None)?;
            }
            if terminal::ready(s.as_raw_fd(), -1, 0)?.0 {
                return Ok(false);
            }
            self.entry(true, self.primary_name.clone())?;
            self.writer(s)?;
            return Ok(false);
        }
        // A distinct verb makes older supervisors refuse rather than
        // silently ignoring the review suffix. Keep raw control separate.
        let choice = if let Some(action @ ("watch" | "request" | "separate")) =
            choice.strip_prefix("join-")
        {
            require!(
                self.writer.is_some() && self.lease == id,
                "writer changed; reopen the review"
            );
            require!(
                self.review_current(answer)?,
                "Terminal occupancy changed; reopen the review"
            );
            action
        } else {
            choice
        };
        if matches!(
            choice,
            "attach" | "rejoin" | "separate" | "request" | "grant"
        ) {
            super::require_custody(self.ws)?;
        }
        if choice == "rejoin" {
            require!(
                self.review_current(answer)?,
                "Terminal changed; review detached shells again"
            );
        }
        if matches!(choice, "attach" | "rejoin") {
            let shell = self
                .shells
                .iter_mut()
                .find(|sh| sh.id == id)
                .ok_or_else(|| Error::Refused("no such shell".into()))?;
            require!(shell.stream.is_none(), "shell is already attached");
            if self.cfg.checkpoints.open() {
                self.capture("reattach", None)?;
            }
            let shell = self.shells.iter_mut().find(|sh| sh.id == id).unwrap();
            writeln!(s, "attached {id}")?;
            shell.screen.repaint(s)?;
            shell.stream = Some(s.try_clone()?);
            self.admissions += 1;
            return Ok(false);
        }
        if choice == "leaving" {
            if let Some(shell) = self.shells.iter_mut().find(|sh| sh.id == id) {
                require_writer(shell.stream.as_ref(), s)?;
                terminal::drain_input(
                    shell.stream.as_mut().unwrap(),
                    &mut shell.master,
                    &mut shell.screen,
                )?;
                shell.stream = None;
                writeln!(s, "detach")?;
                return Ok(false);
            }
        }
        require!(
            self.writer.is_some() && self.lease == id,
            "writer changed; reopen the review"
        );
        if matches!(choice, "leaving" | "grant" | "decline" | "end") {
            require_writer(self.writer.as_ref(), s)?;
        }
        match choice {
            "watch" => self.watch(s)?,
            "request" => {
                require!(self.pending.is_none(), "another request is pending");
                let peer = rustix::net::sockopt::socket_peercred(&*s)?;
                self.pending = Some(Pending {
                    id: Uuid::new_v4(),
                    socket: s.try_clone()?,
                    review: None,
                    pid: peer.pid.as_raw_nonzero().get() as u32,
                    until: Instant::now() + Duration::from_secs(30),
                });
                self.admissions += 1;
            }
            "separate" => {
                require!(
                    self.shells.len() < super::MAX_SHELLS,
                    "extra shell limit reached"
                );
                super::require_routes(&self.cfg, self.broker.as_ref())?;
                super::check_entry_directory(self.ws, &self.cfg, &self.cfg.entry)?;
                crate::tools::check_launch(self.ws, None)?;
                if self.cfg.checkpoints.open() {
                    self.capture("open", None)?;
                }
                let (master, child) =
                    self.spawn_terminal("shell", &self.cfg.lifecycle.shell().command(), None)?;
                let id = Uuid::new_v4();
                self.shells.push(Shell {
                    id,
                    screen: Default::default(),
                    master,
                    child,
                    stream: Some(s.try_clone()?),
                });
                self.admissions += 1;
                writeln!(s, "attached {id}")?;
            }
            "leaving" => {
                if let Some((master, _)) = &mut self.job {
                    terminal::drain_input(self.writer.as_mut().unwrap(), master, &mut self.screen)?;
                }
                if let Some(p) = &mut self.pending {
                    let review = s.try_clone()?;
                    writeln!(s, "host client {} request {}", p.pid, p.id)?;
                    p.review = Some(review);
                } else if self.cfg.lifecycle.on_detach == "stop"
                    && super::require_custody(self.ws).is_ok()
                    && self.watchers.is_empty()
                    && self.shells.is_empty()
                {
                    let (save, impact) = crate::actions::save_review(self.ws, &self.cfg, "stop")?;
                    let effect = match impact {
                        None => "No Stop checkpoint.".to_owned(),
                        Some(impact) => {
                            let mut text = format!(
                                "Save Stop checkpoint. Expiring: {} ({} with conversations).",
                                impact.next.expiring.len(),
                                impact.next.expiring_sessions.len()
                            );
                            if impact.next.byte_budget.is_some() {
                                text.push_str(" Byte limit may expire more.");
                            }
                            if impact.space.low() {
                                text.push_str(" Low storage.");
                            }
                            text
                        }
                    };
                    writeln!(s, "last {save}:{} {effect}", self.census()?.revision)?;
                } else {
                    self.writer = None;
                    writeln!(s, "detach")?;
                }
            }
            "end" => {
                require!(
                    answer
                        .split_once(':')
                        .is_some_and(|(save, census)| [save, census]
                            .iter()
                            .all(|part| part.len() == 64
                                && part.bytes().all(|b| b.is_ascii_hexdigit()))),
                    "Invalid last-writer review"
                );
                require!(
                    self.cfg.lifecycle.on_detach == "stop"
                        && self.pending.is_none()
                        && self.watchers.is_empty()
                        && self.shells.is_empty(),
                    "occupancy changed"
                );
                let action = match ticket {
                    Some(id) => {
                        format!("shutdown {} {id} reviewed {answer} stop", self.scope.epoch)
                    }
                    None => format!("reviewed {answer} stop"),
                };
                return self.handle(s, &action, bay_execution::resources::now_ms());
            }
            "grant" | "decline" => {
                let p = self
                    .pending
                    .as_ref()
                    .ok_or_else(|| Error::Refused("request expired".into()))?;
                require!(
                    answer == format!("host client {} request {}", p.pid, p.id)
                        && Instant::now() < p.until,
                    "stale handoff"
                );
                let mut p = self.pending.take().unwrap();
                if choice == "decline" {
                    let _ = writeln!(p.socket, "err request declined");
                    writeln!(s, "declined")?;
                } else {
                    if self.cfg.checkpoints.handoff() {
                        self.capture("handoff", None)?;
                    }
                    require!(
                        Instant::now() < p.until
                            && !terminal::ready(p.socket.as_raw_fd(), -1, 0)?.0,
                        "request expired or disconnected"
                    );
                    self.writer(&mut p.socket)?;
                    writeln!(s, "transferred")?;
                }
            }
            _ => return Err(Error::Refused("unsupported terminal operation".into())),
        }
        Ok(false)
    }
    fn timer_remaining(&self) -> Option<u64> {
        timer_remaining(
            self.cfg.checkpoints.interval_minutes,
            self.problems.cleanup,
            self.last_save,
        )
    }

    pub(super) fn timer_report(&self) -> super::CheckpointTimer {
        super::CheckpointTimer {
            interval_minutes: self.cfg.checkpoints.interval_minutes,
            remaining_seconds: self.timer_remaining(),
            suspended: self.problems.cleanup && self.cfg.checkpoints.interval_minutes > 0,
            terminal_present: self.job.is_some() || !self.shells.is_empty(),
        }
    }

    // A waiting Stop owns this tick. Start the next interval after capture
    // finishes, even when the scan took longer than the interval.
    pub(super) fn timed_save(&mut self, listener: &std::os::unix::net::UnixListener) -> Result<()> {
        if (self.job.is_none() && self.shells.is_empty())
            || self.timer_remaining() != Some(0)
            // A probe can precede Stop in the accept queue. Leave the deadline
            // due while servicing waiting clients, including disconnected ones.
            || terminal::ready(listener.as_raw_fd(), -1, 0)?.0
            || super::require_custody(self.ws).is_err()
        {
            return Ok(());
        }
        self.problems.storage = self.capture("timer", None).err().map(|err| err.to_string());
        self.last_save = Instant::now();
        Ok(())
    }

    pub(super) fn maintain(
        &mut self,
        listener: &std::os::unix::net::UnixListener,
        delivery: &mut terminal::Delivery,
    ) -> Result<bool> {
        self.watchers
            .retain(|s| matches!(terminal::ready(s.as_raw_fd(), -1, 0), Ok((false, _))));
        if self.pending.as_ref().is_some_and(|p| {
            self.writer.is_none()
                || Instant::now() >= p.until
                || !matches!(terminal::ready(p.socket.as_raw_fd(), -1, 0), Ok((false, _)))
        }) {
            if let Some(mut p) = self.pending.take() {
                let _ = writeln!(p.socket, "err request expired or writer disconnected");
            }
        }
        let mut index = 0;
        while index < self.shells.len() {
            if self.shells[index].pump(delivery)? {
                self.shells.swap_remove(index);
            } else {
                index += 1;
            }
        }
        if self
            .follow_offer
            .as_ref()
            .is_some_and(|offer| Instant::now() >= offer.until)
        {
            self.follow_offer = None;
        }
        if self.job.is_some() || !self.shells.is_empty() || self.follow_offer.is_some() {
            self.empty.busy();
            return Ok(false);
        }
        if self.problems.any() || !self.empty.armed(&self.cfg.lifecycle) {
            return Ok(false);
        }
        if !self.scope.verified_empty() || super::require_custody(self.ws).is_err() {
            self.empty.cancel();
            return Ok(false);
        }
        let Some(reason) = self.empty.verified(&self.cfg.lifecycle) else {
            return Ok(false);
        };
        // The run owns the workspace lock throughout. A queued client wins
        // this tick, including an explicit Stop racing an empty deadline.
        if terminal::ready(listener.as_raw_fd(), -1, 0)?.0 {
            return Ok(false);
        }
        let root = self.ws.parent().unwrap().parent().unwrap();
        if !crate::config::load(root, self.ws).is_ok_and(|current| current == self.cfg)
            || !self.scope.verified_empty()
            || super::require_custody(self.ws).is_err()
        {
            self.empty.cancel();
            return Ok(false);
        }
        match self.prepare_stop(false, Some(reason)) {
            Ok(point) => self.record_stop(None, reason, false, point),
            Err(e) => {
                self.problems.storage = Some(e.to_string());
                return Ok(false);
            }
        }
        Ok(true)
    }
}
