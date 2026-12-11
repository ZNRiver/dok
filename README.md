<!-- Modified for Dok from Terax by Crynta. See NOTICE. -->
<p align="center">
  <img src="public/logo.png" width="112" height="112" alt="Dok logo" />
</p>

<h1 align="center">Dok</h1>

<p align="center">A development terminal with a code editor, Git, SSH, and SFTP in one window.</p>

<p align="center">
  <a href="https://github.com/ZNRiver/dok/releases">Releases</a> ·
  <a href="https://github.com/ZNRiver/dok/actions/workflows/ci.yml">CI builds</a> ·
  <a href="#development">Build from source</a>
</p>

![Dok terminal with two split panes showing a Vite dev server and a shell running Git and Bun commands](docs/images/terminal.png)

Run a development server in one pane and keep Git, tests, or a remote shell in another. The screenshots below use a sample workspace and demo data.

## Features

- **Terminal** with tabs, split panes, and rendering powered by Ghostty VT.
- **Code editor** with VS Code–style shortcuts, syntax highlighting, optional language server support, and Markdown preview.
- **File explorer and Git** for browsing files, renaming with `F2`, reviewing diffs, staging changes, and browsing commit history.
- **SSH and SFTP** to open saved connections in the terminal and browse, upload, download, or edit remote files.
- **Web previews** for opening a local development server in a Dok tab.
- **Settings backup** in a single `.dok-backup` file. Password-protected exports can include SSH credentials and provider API keys.
- **AI agents** that use your own API keys or local endpoints such as Ollama and LM Studio. Configure models under **Settings → Models**.

## Workspace tour

### Editor and file explorer

![Dok editing a TypeScript test beside the project file tree](docs/images/editor.png)

Open source files from the sidebar and edit them in place. Press `F2` to rename a selected file in the explorer, or use familiar shortcuts such as `Alt+↑` and `Alt+↓` to move lines in the editor.

### Git history

![Dok's Git history showing a branch merge, commit subjects, authors, and file change counts](docs/images/git-history.png)

Follow branches and merges in the commit graph. Select a commit to inspect its changed files and open a diff.

### SSH and SFTP

![Dok's SSH sidebar showing saved connections and remote files over SFTP](docs/images/ssh-sftp.png)

Open **SSH → Connections** in the sidebar to add a server. Authenticate with a password or import or paste a private key. Click a saved connection to open a terminal session, or switch to **Files** to work with remote files.

### Themes

![Dok theme settings showing color swatches and built-in presets including Tokyo Night](docs/images/themes.png)

Pick a preset or create and import a custom theme under **Settings → Themes**. You can also configure a background image and choose a separate editor theme.

### Backup

![The Backup tab in Dok Settings with password encryption and export and import controls](docs/images/backup.png)

Open **Settings → Backup** or click **Backup** in the status bar. An encrypted export includes your saved SSH connections and their credentials. When you import an encrypted backup, Dok asks for the password and shows a summary before applying the settings.

## Installation

Published versions are available on the [Releases page](https://github.com/ZNRiver/dok/releases). To try a development build, open a successful [CI run](https://github.com/ZNRiver/dok/actions/workflows/ci.yml) and download the artifact for your platform.

| Platform | Architectures | Packages |
| --- | --- | --- |
| Windows | x64, ARM64, and x86 | `.exe` installer |
| macOS | Apple silicon and Intel | `.dmg` |
| Linux | x64 and ARM64 | `.deb`, `.rpm`, and `.AppImage` |

## Development

Install Bun 1.4.5, stable Rust, and the Tauri prerequisites for your platform. [Bun](https://bun.sh/) · [Rust](https://rustup.rs/) · [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)

```bash
git clone https://github.com/ZNRiver/dok.git
cd dok
bun install --frozen-lockfile
bun run tauri dev
```

Build a production package with:

```bash
bun run tauri build -- --locked
```

On Windows x64, run `bun run tauri build --bundles nsis -- --locked` in PowerShell with the x64 MSVC Rust toolchain. The installer is written to `src-tauri/target/release/bundle/nsis/`.

Run the project checks with:

```bash
bun run check-types
bun run test
cargo test --manifest-path src-tauri/Cargo.toml --workspace --locked
```

CI checks the frontend before running the platform build matrix and Rust tests. Releases are triggered manually with a tag such as `v0.0.1`. [CI workflow](.github/workflows/ci.yml) · [Release workflow](.github/workflows/release.yml)

## License

Dok is derived from Terax by Crynta and is licensed under Apache 2.0. Third-party license terms are included with the distribution. [Terax](https://github.com/crynta/terax-ai) · [LICENSE](LICENSE) · [NOTICE](NOTICE)
