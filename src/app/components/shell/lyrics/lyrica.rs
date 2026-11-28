//! Which Lyrica instance to use, and the local container Riff can start.

use riff_config::{Setting, SettingsStore};

use riff_api::lyrics::LYRICA_PUBLIC_URL;

pub const LOCAL_URL: &str = "http://127.0.0.1:7860";
const CONTAINER_NAME: &str = "riff-lyrica";
/// Published by the Lyrica project from its main branch.
const IMAGE: &str = "ghcr.io/wilooper/lyrica:edge";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricaMode {
    Public,
    Custom,
    Local,
    Off,
}

impl LyricaMode {
    pub const ALL: [LyricaMode; 4] = [Self::Public, Self::Custom, Self::Local, Self::Off];

    fn key(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Custom => "custom",
            Self::Local => "local",
            Self::Off => "off",
        }
    }

    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as u32
    }

    pub fn from_index(index: u32) -> Self {
        Self::ALL.get(index as usize).copied().unwrap_or(Self::Public)
    }
}

pub struct LyricaSettings {
    store: SettingsStore,
}

impl LyricaSettings {
    pub fn new() -> Self {
        Self {
            store: SettingsStore::new(),
        }
    }

    pub fn mode(&self) -> LyricaMode {
        let value = self.store.string(Setting::LyricaMode);
        LyricaMode::ALL
            .iter()
            .copied()
            .find(|m| m.key() == value)
            .unwrap_or(LyricaMode::Public)
    }

    pub fn set_mode(&self, mode: LyricaMode) {
        if let Err(e) = self.store.set_string(Setting::LyricaMode, mode.key()) {
            warn!("Could not save the Lyrica mode: {e}");
        }
    }

    pub fn custom_url(&self) -> String {
        self.store.string(Setting::LyricaUrl)
    }

    pub fn set_custom_url(&self, url: &str) {
        if let Err(e) = self.store.set_string(Setting::LyricaUrl, url) {
            warn!("Could not save the Lyrica URL: {e}");
        }
    }

    /// The instance to ask in the current mode.
    pub fn url(&self) -> Option<String> {
        match self.mode() {
            LyricaMode::Public => Some(LYRICA_PUBLIC_URL.to_owned()),
            LyricaMode::Custom => Some(self.custom_url()).filter(|u| !u.trim().is_empty()),
            LyricaMode::Local => Some(LOCAL_URL.to_owned()),
            LyricaMode::Off => None,
        }
    }
}

fn container_runtime() -> Option<std::path::PathBuf> {
    glib::find_program_in_path("podman").or_else(|| glib::find_program_in_path("docker"))
}

async fn run(args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let process = gio::Subprocess::newv(
        args,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|e| e.to_string())?;
    let (stdout, stderr) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.to_string())?;
    if process.is_successful() {
        Ok(stdout.map(|s| s.to_string()).unwrap_or_default())
    } else {
        Err(stderr
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "the container runtime failed".into()))
    }
}

/// Starts the local Lyrica container unless it is already running. The image
/// is pulled on first use, which can take a while.
pub async fn start_local() -> Result<(), String> {
    let runtime = container_runtime().ok_or("neither podman nor docker is installed")?;
    let rt = runtime.as_os_str();
    let running = run(&[
        rt,
        "ps".as_ref(),
        "--quiet".as_ref(),
        "--filter".as_ref(),
        format!("name=^{CONTAINER_NAME}$").as_ref(),
    ])
    .await?;
    if !running.trim().is_empty() {
        return Ok(());
    }
    run(&[
        rt,
        "run".as_ref(),
        "--detach".as_ref(),
        "--rm".as_ref(),
        "--name".as_ref(),
        CONTAINER_NAME.as_ref(),
        // Only reachable from this machine.
        "--publish".as_ref(),
        "127.0.0.1:7860:7860".as_ref(),
        "--env".as_ref(),
        "LYRICA_ENV=production".as_ref(),
        IMAGE.as_ref(),
    ])
    .await
    .map(|_| ())
}

pub async fn stop_local() -> Result<(), String> {
    let runtime = container_runtime().ok_or("neither podman nor docker is installed")?;
    run(&[runtime.as_os_str(), "stop".as_ref(), CONTAINER_NAME.as_ref()])
        .await
        .map(|_| ())
}
