// Added for Dok. Licensed under Apache-2.0.
use std::collections::HashMap;
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use portable_pty::CommandBuilder;
use serde::Serialize;
use tauri::{ipc::Channel, AppHandle, Manager, Webview};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use super::ssh_profiles::{load_credential, Authentication, Profile};

const AUTH_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_PROMPT: usize = 4096;
const MAX_ANSWER: usize = 1023; // OpenSSH askpass buffer, excluding its terminator.

#[derive(Default)]
pub struct Prompts(Mutex<HashMap<String, oneshot::Sender<Option<String>>>>);

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PromptEvent {
    Trust {
        id: String,
        host: String,
        fingerprint: String,
    },
    Passphrase {
        id: String,
        host: String,
    },
    Dismiss {
        id: String,
    },
}

#[tauri::command]
pub fn ssh_answer_prompt(
    webview: Webview,
    state: tauri::State<'_, Prompts>,
    id: String,
    answer: Option<String>,
) -> Result<(), String> {
    if webview.label() != "main" {
        return Err("SSH prompts belong to the main Dok window.".into());
    }
    if answer
        .as_deref()
        .is_some_and(|answer| !valid_answer(answer))
    {
        return Err("The answer is too long or contains a control character.".into());
    }
    if let Some(sender) = state.0.lock().unwrap().remove(&id) {
        let _ = sender.send(answer);
    }
    Ok(())
}

pub(crate) struct Prepared {
    pub command: CommandBuilder,
    pub resources: Resources,
}

pub(crate) struct Resources {
    stop: Option<oneshot::Sender<()>>,
    // OpenSSH reads the identity from disk. Keep its user-private directory
    // alive through authentication and remove it immediately when SSH exits.
    _identity: Option<tempfile::TempDir>,
}

impl Drop for Resources {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

fn token() -> Result<String, String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| "Could not start SSH authentication.")?;
    Ok(format!("{:032x}", u128::from_be_bytes(random)))
}

fn openssh() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let standard = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .map(|root| root.join("System32/OpenSSH/ssh.exe"));
    #[cfg(not(windows))]
    let standard = Some(PathBuf::from("/usr/bin/ssh"));
    standard
        .filter(|path| path.is_file())
        .or_else(|| which::which("ssh").ok())
        .ok_or_else(|| "Install OpenSSH Client to open SSH connections in Dok.".into())
}

fn build_command(
    executable: PathBuf,
    profile: &Profile,
    identity: Option<PathBuf>,
    sftp: bool,
) -> CommandBuilder {
    let mut command = CommandBuilder::new(executable);
    if sftp {
        command.args(["-T", "-s"]);
    } else {
        command.arg("-tt");
    }
    command.args([
        "-F",
        "none",
        "-o",
        "StrictHostKeyChecking=ask",
        "-o",
        "UpdateHostKeys=no",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "IdentityAgent=none",
        "-o",
        "NumberOfPasswordPrompts=1",
        "-o",
        "ServerAliveInterval=30",
    ]);
    if let Some(path) = identity {
        command.args([
            "-o",
            "PreferredAuthentications=publickey",
            "-o",
            "IdentitiesOnly=yes",
            "-i",
        ]);
        command.arg(path);
    } else {
        command.args(["-o", "PreferredAuthentications=password"]);
    }
    command.args([
        "-p",
        &profile.port.to_string(),
        "-l",
        &profile.username,
        "--",
        &profile.host,
    ]);
    if sftp {
        command.arg("sftp");
    }
    command.env("TERM", "xterm-256color");
    command.env("LANG", "C");
    command.env("LC_ALL", "C");
    command.env("SSH_ASKPASS_REQUIRE", "force");
    command.env_remove("SSH_ASKPASS_PROMPT");
    command
}

fn identity_file(app: &AppHandle, key: &str) -> Result<(tempfile::TempDir, PathBuf), String> {
    let root = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let dir = tempfile::Builder::new()
        .prefix("ssh-identity-")
        .tempdir_in(root)
        .map_err(|error| error.to_string())?;
    let path = dir.path().join("identity.key");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(|error| error.to_string())?;
    if key.starts_with("PuTTY-User-Key-File-") {
        let puttygen = which::which("puttygen").map_err(|_| {
            "This PuTTY key needs PuTTYgen. Install it or save the key in OpenSSH format."
        })?;
        let input_path = dir.path().join("putty.key");
        let mut input = options
            .open(&input_path)
            .map_err(|error| error.to_string())?;
        input
            .write_all(key.as_bytes())
            .map_err(|error| error.to_string())?;
        drop(input);
        drop(file);
        let mut convert = Command::new(puttygen);
        convert
            .arg(&input_path)
            .args(["-O", "private-openssh", "-o"])
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            convert.creation_flags(0x08000000);
        }
        let output = super::proc::capture::run(
            &mut convert,
            Duration::from_secs(5),
            super::proc::capture::Limits {
                stdout: 1024,
                stderr: 1024,
                stop_on_stdout_cap: true,
            },
        )
        .map_err(|_| "Could not open PuTTYgen.")?;
        if output.exit_code != Some(0) || !std::fs::metadata(&path).is_ok_and(|file| file.len() > 0)
        {
            return Err(
                "Could not convert the PuTTY key. Export it as an OpenSSH key and import it again."
                    .into(),
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|error| error.to_string())?;
        }
        std::fs::remove_file(&input_path).map_err(|error| error.to_string())?;
    } else {
        file.write_all(key.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    Ok((dir, path))
}

pub(crate) fn prepare(
    app: &AppHandle,
    id: &str,
    events: Channel<PromptEvent>,
) -> Result<Prepared, String> {
    prepare_for(app, id, events, false)
}

pub(super) fn prepare_sftp(
    app: &AppHandle,
    id: &str,
    events: Channel<PromptEvent>,
) -> Result<(tokio::process::Command, Resources), String> {
    let Prepared { command, resources } = prepare_for(app, id, events, true)?;
    let (program, args) = command
        .get_argv()
        .split_first()
        .ok_or("Missing OpenSSH executable.")?;
    let mut process = Command::new(program);
    process.args(args).env_remove("SSH_ASKPASS_PROMPT");
    for name in [
        "LANG",
        "LC_ALL",
        "SSH_ASKPASS_REQUIRE",
        "SSH_ASKPASS",
        "DOK_SSH_ASKPASS_ADDRESS",
        "DOK_SSH_ASKPASS_TOKEN",
    ] {
        if let Some(value) = command.get_env(name) {
            process.env(name, value);
        }
    }
    process
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(0x08000000);
    }
    let mut process = tokio::process::Command::from(process);
    process.kill_on_drop(true);
    Ok((process, resources))
}

fn prepare_for(
    app: &AppHandle,
    id: &str,
    events: Channel<PromptEvent>,
    sftp: bool,
) -> Result<Prepared, String> {
    let (profile, credential) = load_credential(app, id)?;
    let executable = openssh()?;
    let helper =
        super::control::find_bundled_cli().ok_or("Dok's SSH authentication helper is missing.")?;
    let (identity, identity_path, password) = match profile.authentication {
        Authentication::PrivateKey => {
            let (identity, path) = identity_file(app, &credential)?;
            (Some(identity), Some(path), None)
        }
        Authentication::Password if valid_answer(&credential) => (None, None, Some(credential)),
        Authentication::Password => {
            return Err("The saved SSH password is too long for OpenSSH.".into())
        }
    };
    let mut command = build_command(executable, &profile, identity_path, sftp);
    let listener =
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|error| error.to_string())?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let secret = token()?;
    command.env("SSH_ASKPASS", helper);
    command.env(
        "DOK_SSH_ASKPASS_ADDRESS",
        listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .to_string(),
    );
    command.env("DOK_SSH_ASKPASS_TOKEN", &secret);
    let (stop, stopped) = oneshot::channel();
    let resources = Resources {
        stop: Some(stop),
        _identity: identity,
    };
    let app = app.clone();
    let host = if profile.host.contains(':') {
        format!("[{}]:{}", profile.host, profile.port)
    } else {
        format!("{}:{}", profile.host, profile.port)
    };
    let broker = Broker { app, events, host };
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = TcpListener::from_std(listener) else {
            return;
        };
        tokio::select! {
            biased;
            _ = stopped => {}
            _ = tokio::time::sleep(AUTH_TIMEOUT) => {}
            _ = broker.serve(listener, secret.as_bytes(), password) => {}
        }
    });
    Ok(Prepared { command, resources })
}

struct Broker {
    app: AppHandle,
    events: Channel<PromptEvent>,
    host: String,
}

impl Broker {
    async fn serve(&self, listener: TcpListener, secret: &[u8], mut password: Option<String>) {
        while let Ok((mut socket, _)) = listener.accept().await {
            let Ok(Ok((confirmation, prompt))) =
                tokio::time::timeout(Duration::from_secs(2), request(&mut socket, secret)).await
            else {
                continue;
            };
            match classify(confirmation, &prompt) {
                Prompt::Password => {
                    if let Some(answer) = password.take() {
                        reply(&mut socket, Some(&answer)).await;
                        break;
                    }
                }
                Prompt::Trust(fingerprint) => {
                    let accepted = self.ask(Some(fingerprint)).await.as_deref() == Some("yes");
                    reply(&mut socket, Some(if accepted { "yes" } else { "no" })).await;
                    if !accepted {
                        break;
                    }
                }
                Prompt::Passphrase if password.is_none() => {
                    let answer = self.ask(None).await;
                    reply(&mut socket, answer.as_deref()).await;
                }
                _ => {}
            }
        }
    }

    async fn ask(&self, fingerprint: Option<&str>) -> Option<String> {
        let id = token().ok()?;
        let (sender, receiver) = oneshot::channel();
        let state = self.app.state::<Prompts>();
        state.0.lock().unwrap().insert(id.clone(), sender);
        let _cleanup = PendingPrompt {
            state: &state,
            events: &self.events,
            id: id.clone(),
        };
        let host = self.host.clone();
        let event = match fingerprint {
            Some(fingerprint) => PromptEvent::Trust {
                id: id.clone(),
                host,
                fingerprint: fingerprint.into(),
            },
            None => PromptEvent::Passphrase {
                id: id.clone(),
                host,
            },
        };
        self.events.send(event).ok()?;
        receiver.await.ok().flatten()
    }
}

struct PendingPrompt<'a> {
    state: &'a Prompts,
    events: &'a Channel<PromptEvent>,
    id: String,
}

impl Drop for PendingPrompt<'_> {
    fn drop(&mut self) {
        self.state.0.lock().unwrap().remove(&self.id);
        let _ = self.events.send(PromptEvent::Dismiss {
            id: self.id.clone(),
        });
    }
}
fn valid_answer(answer: &str) -> bool {
    answer.len() <= MAX_ANSWER && !answer.chars().any(char::is_control)
}

async fn request(socket: &mut TcpStream, secret: &[u8]) -> io::Result<(bool, String)> {
    let mut header = [0u8; 35];
    socket.read_exact(&mut header).await?;
    let difference = header[..32]
        .iter()
        .zip(secret)
        .fold(0, |diff, (a, b)| diff | (a ^ b));
    if difference != 0 || header[32] > 1 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Invalid askpass request",
        ));
    }
    let length = u16::from_be_bytes([header[33], header[34]]) as usize;
    if length > MAX_PROMPT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid askpass prompt length",
        ));
    }
    let mut bytes = vec![0; length];
    socket.read_exact(&mut bytes).await?;
    Ok((
        header[32] == 1,
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}

async fn reply(socket: &mut TcpStream, text: Option<&str>) {
    if let Some(text) = text {
        if socket.write_all(&[1]).await.is_ok() {
            let _ = socket.write_all(text.as_bytes()).await;
        }
    }
}

enum Prompt<'a> {
    Trust(&'a str),
    Password,
    Passphrase,
    Unsupported,
}

fn classify(confirmation: bool, prompt: &str) -> Prompt<'_> {
    // Some Windows OpenSSH builds retain the confirmation hint in the parent
    // process. Authentication is still identified by its own one-line prompt.
    if !prompt.contains(['\n', '\r']) {
        if prompt.trim_end().ends_with("'s password:") {
            return Prompt::Password;
        }
        if prompt.starts_with("Enter passphrase for key ") {
            return Prompt::Passphrase;
        }
    }
    // Windows OpenSSH 9.5 can omit the confirmation hint on the initial
    // host prompt. Recognize its exact local prompt as a fallback.
    let legacy_host_prompt = prompt.starts_with("The authenticity of host ")
        && prompt
            .trim_end()
            .ends_with("continue connecting (yes/no/[fingerprint])?");
    if confirmation || legacy_host_prompt {
        if let Some(fingerprint) = prompt
            .split_whitespace()
            .map(|word| word.trim_end_matches('.'))
            .find(|candidate| {
                candidate.strip_prefix("SHA256:").is_some_and(|hash| {
                    hash.len() == 43
                        && hash
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
                })
            })
        {
            return Prompt::Trust(fingerprint);
        }
    }
    Prompt::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_recognized_prompts_can_get_credentials_or_trust() {
        assert!(matches!(
            classify(true, "admin@server's password: "),
            Prompt::Password
        ));
        assert!(matches!(
            classify(true, "Enter passphrase for key '/tmp/key': "),
            Prompt::Passphrase
        ));
        let fingerprint = "SHA256:abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ";
        let host = format!("The authenticity of host cannot be established.\nED25519 key fingerprint is {fingerprint}.\nContinue?");
        assert!(matches!(classify(true, &host), Prompt::Trust(value) if value == fingerprint));
        assert!(matches!(classify(false, &host), Prompt::Unsupported));
        let windows = format!("The authenticity of host 'server' can't be established.\nRSA key fingerprint is {fingerprint}.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ");
        assert!(matches!(classify(false, &windows), Prompt::Trust(value) if value == fingerprint));
        assert!(matches!(
            classify(true, "Unexpected prompt"),
            Prompt::Unsupported
        ));
        assert!(!valid_answer("token\nsecond line"));
    }
}
