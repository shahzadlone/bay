//! Review a warm attachment without monopolizing the supervisor's control socket.
use super::{Config, Error, Result, Run, UnixStream, clients, config, connect, request};
use serde_json::Value;
use std::{
    io::{self, IsTerminal, Write},
    path::Path,
};

pub(crate) fn primary_label(cfg: &Config, status: &Value) -> Result<String> {
    if status["primary"] == false {
        return Ok("No primary terminal".into());
    }
    let name = status["primary_preset"].as_str();
    let entry = match name {
        Some(name) => cfg.named(name)?,
        None => &cfg.entry,
    };
    let program = match status["primary_shell"].as_bool() {
        Some(true) => cfg.lifecycle.shell().label(),
        Some(false) if entry.kind == "shell" => "custom shell",
        Some(false) => &entry.kind,
        None => return Err(Error::Refused("Terminal identity unavailable".into())),
    };
    Ok(match name {
        Some(name) => format!("Current: {name} ({program})"),
        None => format!("Current: {program}"),
    })
}

pub(crate) fn review_terminal(ws: &Path, cfg: &Config, action: &str) -> Result<(String, String)> {
    let pin = config::digest(cfg)?;
    let reply = request(
        &mut connect(ws)?,
        &format!("terminal-preview {action} {pin}"),
    )?;
    let (revision, status): (String, Value) = serde_json::from_str(&reply)?;
    let description = primary_label(cfg, &status)?;
    Ok((revision, description))
}

pub(crate) fn enter_reviewed(ws: &Path, cfg: &Config, action: &str, revision: &str) -> Result<()> {
    require!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "interactive terminal required"
    );
    let mut socket = connect(ws)?;
    socket.set_read_timeout(None)?;
    let pin = config::digest(cfg)?;
    let reply = request(
        &mut socket,
        &format!("terminal-enter {action} {pin} {revision}"),
    )?;
    if let Some(lease) = reply.strip_prefix("occupied ") {
        return clients::occupied(ws, cfg, lease);
    }
    if reply.starts_with("attached ") {
        return clients::notify(&mut socket, action == "watch", ws, cfg, &reply);
    }
    require!(
        action == "open" && cfg.entry.kind == "none",
        "unexpected terminal response"
    );
    println!("{reply}");
    Ok(())
}

impl Run<'_> {
    fn target(&self, action: &str, pin: &str) -> Result<String> {
        require!(
            matches!(action, "open" | "watch"),
            "invalid terminal action"
        );
        config::digest(&(
            action,
            pin,
            self.scope.epoch,
            self.primary_launch,
            self.census()?.revision,
            self.job
                .as_ref()
                .map(|_| (&self.primary_name, self.primary_shell)),
            self.follow_offer.is_some(),
        ))
    }

    pub(super) fn preview(&self, stream: &mut UnixStream, op: &str) -> Result<()> {
        let (action, pin) = parts(op)?;
        require!(
            pin == config::digest(&self.cfg)?,
            "Workspace changed; refresh and review again"
        );
        require!(
            action != "watch" || self.job.is_some(),
            "No primary terminal to watch"
        );
        self.admit_entry(action)?;
        let status = serde_json::json!({
            "primary":self.job.is_some(),
            "primary_preset":self.job.as_ref().and(self.primary_name.as_deref()),
            "primary_shell":self.job.as_ref().map(|_|self.primary_shell),
        });
        writeln!(
            stream,
            "{}",
            serde_json::to_string(&(self.target(action, pin)?, status))?
        )?;
        Ok(())
    }

    pub(super) fn validate_target<'a>(&self, op: &'a str, pin: &str) -> Result<&'a str> {
        let (action, approval) = parts(op)?;
        require!(
            approval.split_once(' ') == Some((pin, self.target(action, pin)?.as_str()))
                && self.clients_current()?,
            "Terminal changed; review again"
        );
        Ok(action)
    }
}

fn parts(op: &str) -> Result<(&str, &str)> {
    op.split_once(' ')
        .and_then(|(_, rest)| rest.split_once(' '))
        .ok_or_else(|| Error::Refused("invalid terminal review".into()))
}
