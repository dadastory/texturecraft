use clap::Args;

use super::cache_cap::CacheCap;

/// The desktop app's settings every command works with: read from its saved settings, unless
/// --no-prefs, then each flag given wins
#[derive(Args, Debug, Default)]
pub(crate) struct PrefsArgs {
    /// Ignore the desktop app's saved settings and start from the defaults
    #[arg(long, global = true)]
    pub(crate) no_prefs: bool,
    /// Folder of brushes, project templates and export templates (Settings > Files > Data folder)
    #[arg(long, global = true, value_name = "DIR", value_parser = absolute_folder)]
    pub(crate) data_folder: Option<String>,
    /// Worker threads (0: one per logical CPU)
    #[arg(long, global = true, value_name = "N")]
    pub(crate) threads: Option<u32>,
    /// Cores saving, export, import and bakes leave free
    #[arg(long, global = true, value_name = "N")]
    pub(crate) reserved_cores: Option<u32>,
    /// Share of free RAM saving, export and import may use, in percent
    #[arg(long, global = true, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(0..=100))]
    pub(crate) ram_percent: Option<u8>,
    /// Largest decompressed project accepted on open, in GiB
    #[arg(long, global = true, value_name = "GIB", value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) open_limit_gib: Option<u32>,
    /// A cap on the rebuildable caches in MiB, or `auto` to keep them while memory is free
    #[arg(long, global = true, value_name = "MIB|auto", value_parser = cache_cap)]
    pub(crate) cache_budget_mib: Option<CacheCap>,
    /// Undo steps kept (0: every step)
    #[arg(long, global = true, value_name = "N")]
    pub(crate) undo_steps: Option<u32>,
    /// Cast bake rays on the GPU when one is available
    #[arg(long, global = true, value_name = "BOOL")]
    pub(crate) gpu_raytracing: Option<bool>,
}

/// Resolve the CLI path while clap can still report an unusable argument.
fn absolute_folder(folder: &str) -> Result<String, String> {
    if folder.trim().is_empty() {
        return Ok(folder.to_owned());
    }

    let path = std::path::Path::new(folder);
    let resolved = if path.is_absolute() { path.to_path_buf() } else { std::path::absolute(path).map_err(|error| error.to_string())? };

    resolved.into_os_string().into_string().map_err(|_| "the resolved data folder is not Unicode".to_owned())
}

/// `--cache-budget-mib`: `auto` or a cap in MiB
fn cache_cap(text: &str) -> Result<CacheCap, String> {
    if text.trim().eq_ignore_ascii_case("auto") {
        return Ok(CacheCap(None));
    }

    text.trim().parse::<u32>().map(|mib| CacheCap(Some(mib))).map_err(|_| format!("expected a number of MiB or auto, not {text}"))
}

impl PrefsArgs {
    /// The saved settings (or the defaults with --no-prefs) with the flags applied
    pub(crate) fn prefs(&self) -> texturecraft_automation::DesktopPrefs {
        let saved = if self.no_prefs { texturecraft_automation::DesktopPrefs::default() } else { texturecraft_automation::DesktopPrefs::load() };
        self.apply_to(saved)
    }

    /// `prefs` with each given flag applied
    pub(super) fn apply_to(&self, mut prefs: texturecraft_automation::DesktopPrefs) -> texturecraft_automation::DesktopPrefs {
        if let Some(folder) = &self.data_folder {
            prefs.data_folder.clone_from(folder);
        }

        prefs.work_threads = self.threads.unwrap_or(prefs.work_threads);
        prefs.reserved_cores = self.reserved_cores.unwrap_or(prefs.reserved_cores);
        prefs.save_ram_percent = self.ram_percent.unwrap_or(prefs.save_ram_percent);
        prefs.project_open_limit_gib = self.open_limit_gib.unwrap_or(prefs.project_open_limit_gib);
        prefs.cache_budget_mib = self.cache_budget_mib.map_or(prefs.cache_budget_mib, |cap| cap.0);
        prefs.undo_history_steps = self.undo_steps.unwrap_or(prefs.undo_history_steps);
        prefs.gpu_raytracing = self.gpu_raytracing.unwrap_or(prefs.gpu_raytracing);
        prefs
    }
}
