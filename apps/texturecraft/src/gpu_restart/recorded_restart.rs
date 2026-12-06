use std::ffi::OsString;

use super::RestartHost;

#[derive(Default)]
pub(super) struct RecordedRestart {
    pub(super) events: Vec<String>,
    pub(super) started: Vec<Vec<OsString>>,
    pub(super) refuse: bool,
}

impl RestartHost for RecordedRestart {
    fn tell(&mut self, message: &str) {
        self.events.push(format!("tell {message}"));
    }

    fn restart(&mut self, arguments: &[OsString]) -> Result<(), String> {
        self.events.push("restart".into());
        self.started.push(arguments.to_vec());

        if self.refuse { Err("no process".into()) } else { Ok(()) }
    }
}
