//! The window's side of a driver reset (`texturecraft_ui_egui::gpu_reset`): the app has saved the
//! project; tell the user in a native message box (the window cannot draw without its GPU device),
//! finish this run and start TextureCraft again with the project.
//!
//! A run driven through `--control` is not restarted: the port is still held by this process and
//! the script would lose its connection anyway, so it gets the reason and a failing exit code.

use std::ffi::OsString;
use std::path::Path;

use texturecraft_ui_egui::gpu_reset::GpuReset;
use texturecraft_ui_egui::i18n::trf;

mod system_restart;
pub(crate) use system_restart::SystemRestart;

#[cfg(test)]
mod recorded_restart;

/// What a restart needs from the system, so tests can stand in for the message box and the new process
pub(crate) trait RestartHost {
    /// Show `message` to the user and wait until it is read
    fn tell(&mut self, message: &str);
    /// Start TextureCraft with `arguments`
    fn restart(&mut self, arguments: &[OsString]) -> Result<(), String>;
}

/// The arguments of the restarted app: this launch's options (`options`: the Nightly profile,
/// `--gpu`, `--power-pref`), then the project after the option terminator, so no file name is
/// read as an option
pub(crate) fn restart_arguments(options: &[OsString], reopen: Option<&Path>) -> Vec<OsString> {
    let mut arguments = options.to_vec();
    if let Some(project) = reopen {
        arguments.push("--".into());
        arguments.push(project.as_os_str().to_owned());
    }
    arguments
}

/// Tell the user, finish this run (`finish`, before the new process starts so it finds this one
/// ended) and restart. Whether the restart started
pub(crate) fn restart(reset: &GpuReset, options: &[OsString], host: &mut dyn RestartHost, finish: impl FnOnce()) -> bool {
    host.tell(&reset.message);
    finish();
    match host.restart(&restart_arguments(options, reset.reopen.as_deref())) {
        Ok(()) => true,
        Err(error) => {
            let message = match &reset.reopen {
                Some(file) => trf("TextureCraft could not restart: {error}. Start it again and open {file}.", &[("error", &error), ("file", &file.display())]),
                None => trf("TextureCraft could not restart: {error}. Start it again.", &[("error", &error)]),
            };
            host.tell(&message);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::recorded_restart::RecordedRestart;
    use super::*;

    fn reset(reopen: Option<&str>) -> GpuReset {
        GpuReset { message: "reset".into(), reopen: reopen.map(PathBuf::from) }
    }

    #[test]
    fn a_reset_tells_the_user_finishes_the_run_then_restarts_with_the_saved_project() {
        let mut host = RecordedRestart::default();
        let options: Vec<OsString> = vec!["--gpu".into(), "nvidia".into()];
        let mut finished_before_restart = None;

        let restarted = restart(&reset(Some("--odd name.tcraft")), &options, &mut host, || finished_before_restart = Some(true));

        assert!(restarted);
        assert_eq!(finished_before_restart, Some(true));
        assert_eq!(host.events, ["tell reset", "restart"], "the message comes before the new window");
        let arguments = &host.started[0];
        assert_eq!(arguments[..2], options[..], "the launch's options are kept");
        let file = crate::parse_args_from(arguments.iter().map(|argument| argument.to_string_lossy().into_owned())).unwrap().unwrap().file;
        assert_eq!(file.as_deref(), Some("--odd name.tcraft"), "the new app opens the saved project, even when its name looks like an option");
    }

    #[test]
    fn a_failed_restart_says_where_the_project_is() {
        let mut host = RecordedRestart { refuse: true, ..Default::default() };

        let restarted = restart(&reset(Some("copy.tcraft")), &[], &mut host, || {});

        assert!(!restarted);
        assert!(host.events.last().is_some_and(|told| told.starts_with("tell") && told.contains("copy.tcraft")), "{:?}", host.events);
    }
}
