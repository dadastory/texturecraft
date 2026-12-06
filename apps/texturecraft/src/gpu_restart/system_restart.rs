use std::ffi::OsString;

use texturecraft_ui_egui::i18n::tr;

use super::RestartHost;

/// Shows the reset notice and starts a new desktop process.
pub(crate) struct SystemRestart {
    /// Started with `--control`: a script drives the window
    pub(crate) controlled: bool,
}

impl RestartHost for SystemRestart {
    fn tell(&mut self, message: &str) {
        eprintln!("texturecraft: {message}");
        if self.controlled {
            return;
        }

        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title(texturecraft_ui_egui::os_window::name())
            .set_description(message)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }

    fn restart(&mut self, arguments: &[OsString]) -> Result<(), String> {
        if self.controlled {
            return Err(tr("A window started with --control is not restarted.").to_owned());
        }

        texturecraft_ui_egui::gpu_reset::relaunch(arguments)
    }
}
