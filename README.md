<div align="center">

# gplay-cli

[![Crates.io](https://img.shields.io/crates/v/gplay-cli.svg?logo=rust)](https://crates.io/crates/gplay-cli)
[![Rust](https://img.shields.io/badge/rust-2021-orange.svg)](https://www.rust-lang.org)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey.svg)](https://github.com)
</div>

A fast, standalone command-line tool and interactive wizard written in Rust to **search**, **download**, and **install** Android applications directly from the Google Play Store—**without needing a personal Google account**.


---

## ✨ Features

- ⚡ **Zero-Login Required**: Anonymous session negotiation via public Aurora token dispenser with silent auto-refresh.
- 🔒 **100% Authentic Signatures**: Downloads official Google Play binaries with original cryptographic developer signatures.
- 📜 **Smart Version Resolution**: Download by **version name** (e.g. `8.22.2`), **version code** (e.g. `173301`), or `latest` with automatic version suggestion fallback.
- 📦 **Standard `.apks` Bundle Export**: Automatically packages Split APKs into `.apks` bundles saved directly in your current directory.
- 📲 **Optional One-Step ADB Installation**: Seamlessly stream and install APKs or split bundles to connected devices with `gplay-cli install`.
- 🌐 **Proxy Support**: Route all network traffic through HTTP, HTTPS, SOCKS5, or SOCKS5h (remote DNS) proxies via `--proxy` or standard proxy environment variables.
- 🎨 **Interactive TUI**: Easy-to-use terminal wizard for quick searching, browsing versions, and downloading.

---

## 🚀 Installation

### 1. Pre-built Binaries (No Rust Required)

Download the ready-to-run binary for your platform from the [**GitHub Releases**](https://github.com/vichhka-git/gplay-cli/releases/latest) page:

| Platform | Architecture | Binary Archive |
| :--- | :--- | :--- |
| 🍏 **macOS** | Apple Silicon (M1/M2/M3/M4) | [`gplay-cli-aarch64-apple-darwin.tar.gz`](https://github.com/vichhka-git/gplay-cli/releases/latest) |
| 🍏 **macOS** | Intel (x86_64) | [`gplay-cli-x86_64-apple-darwin.tar.gz`](https://github.com/vichhka-git/gplay-cli/releases/latest) |
| 🐧 **Linux** | x86_64 (musl static / glibc) | [`gplay-cli-x86_64-unknown-linux-musl.tar.gz`](https://github.com/vichhka-git/gplay-cli/releases/latest) |
| 🐧 **Linux** | ARM64 / AArch64 | [`gplay-cli-aarch64-unknown-linux-musl.tar.gz`](https://github.com/vichhka-git/gplay-cli/releases/latest) |
| 🪟 **Windows** | x86_64 (64-bit) | [`gplay-cli-x86_64-pc-windows-msvc.zip`](https://github.com/vichhka-git/gplay-cli/releases/latest) |

```bash
# Example for Linux/macOS:
tar -xzf gplay-cli-*.tar.gz
sudo mv gplay-cli /usr/local/bin/
```

---

### 2. Via Cargo (Rust Package Manager)

```bash
cargo install gplay-cli
```

---

### 3. From Source

Ensure you have [Rust & Cargo](https://rustup.rs/) installed:

```bash
# Clone the repository
git clone https://github.com/vichhka-git/gplay-cli.git
cd gplay-cli

# Build optimized release binary
cargo build --release

# Install binary to Cargo bin path (~/.cargo/bin)
cargo install --path .
```

> **Note on ADB**: ADB is **completely optional**. It is only required if you use direct device installation (`gplay-cli install`). Searching, version lookup, and downloading work standalone without ADB or Android SDK.

---

## 🛠️ Usage

> **Tip**: You can use either `gplay-cli` or `gplay` as your terminal command.

### Interactive Wizard (Default)

Launch the interactive prompt by running without arguments:

```bash
gplay-cli
```

---

### Command Line Interface

#### 🔍 Search Apps
```bash
gplay-cli search telegram
gplay-cli search "signal private messenger" --limit 10
```

#### ℹ️ App Details
```bash
gplay-cli info org.thoughtcrime.securesms
```

#### 📜 List Historical Versions
```bash
gplay-cli versions org.thoughtcrime.securesms
```

#### ⬇️ Download App
Files are automatically saved to your current working directory (or custom path with `-o`):
```bash
# Download latest version (saves to ./<pkg>_<ver>.apk or .apks)
gplay-cli download org.thoughtcrime.securesms

# Download specific version by Version Name
gplay-cli download org.thoughtcrime.securesms 8.22.2

# Download specific version by Version Code
gplay-cli download org.thoughtcrime.securesms 173301

# Download to a specific output folder
gplay-cli download org.thoughtcrime.securesms 8.22.2 -o ./my_folder
```

#### 🧲 Hand Off Downloads to aria2
Instead of downloading itself, `gplay-cli download` can pass the Google Play URLs to [aria2](https://aria2.github.io/). Google Play download URLs expire after a while, so start aria2 soon after exporting.

```bash
# Write an aria2 input file, then run it
gplay-cli download org.thoughtcrime.securesms --aria2-input signal.txt
aria2c -i signal.txt

# Or pipe it straight in
gplay-cli download org.thoughtcrime.securesms --aria2-input - | aria2c -i -

# Add tasks to a running aria2 (default endpoint http://localhost:6800/jsonrpc)
gplay-cli download org.thoughtcrime.securesms --aria2-rpc
gplay-cli download org.thoughtcrime.securesms --aria2-rpc http://nas:6800/jsonrpc --aria2-secret <TOKEN> -o /downloads
```

- Files use the same layout as a normal download: a standalone APK becomes `<pkg>_<ver>.apk`, and split APKs go into `<pkg>_<ver>/`. No `.apks` bundle is created; install a split folder with `gplay-cli install <folder>`.
- A relative `-o` is turned into an absolute path on this machine. For a remote aria2, pass an absolute `-o` that exists on that host.
- The RPC secret can also come from the `ARIA2_SECRET` environment variable. The RPC request itself never goes through `--proxy`.
- An `http://` or `https://` `--proxy` is forwarded to aria2 as `all-proxy`. aria2 has no SOCKS support, so a SOCKS proxy is not forwarded.
- A standalone delivery that is really an XAPK/APKS archive is saved as-is under the `.apk` name; the built-in downloader would unpack it.

#### 📲 Direct Install via ADB
Download from Google Play or pass a local file to install directly onto a connected Android device:
```bash
# 1. Download from Google Play and install in one step:
gplay-cli install org.thoughtcrime.securesms
gplay-cli install org.thoughtcrime.securesms 8.22.2

# 2. Install a local .apks bundle:
gplay-cli install ./app.apks

# 3. Install a local folder containing split APKs:
gplay-cli install ./app_splits/

# 4. Install a local standalone .apk:
gplay-cli install ./app.apk
```

#### 🔑 Authentication & Session Management

`gplay-cli` supports both **Zero-Setup Anonymous Mode** and **Custom Google Account Login**:

##### 1. Anonymous Mode (Default — Zero Setup)
By default, `gplay-cli` automatically negotiates an anonymous session using Aurora token dispensers (`auroraoss.com`), registers a simulated Android device profile (Pixel 7a), performs check-in, and caches the session locally in `~/.config/gplay-cli/session.json`.

```bash
gplay-cli auth status     # View active session type (Anonymous vs Custom)
gplay-cli auth refresh    # Acquire a fresh anonymous session
gplay-cli auth logout     # Clear cached credentials
```

##### 2. Custom Google Account Login
To download apps linked to your personal Google account (e.g. your purchased apps, beta tracks, or account-specific licensing), simply use the native `login` command:

```bash
# Interactive sign-in (guides you to sign in via browser):
gplay-cli auth login

# Or pass credentials directly:
gplay-cli auth login --email "your_email@gmail.com" --token "oauth2_4/..."
```

To switch back to anonymous mode at any time, run `gplay-cli auth logout` or `gplay-cli auth refresh`.

#### 🌐 Proxy Support (HTTP / HTTPS / SOCKS5 / SOCKS5h)

All network traffic (token dispenser, Google Play API, Exodus Privacy version lookup, and APK downloads — in both CLI and interactive modes) supports HTTP, HTTPS, SOCKS5, and SOCKS5h proxies:

- **`socks5://`**: Resolves target hostnames locally before connecting through the proxy.
- **`socks5h://`**: Resolves target hostnames remotely on the proxy server (recommended for Tor or avoiding local DNS leaks).

Pass the global `--proxy <URL>` flag before or after any subcommand (with optional `user:pass@` authentication):

```bash
# HTTP proxy
gplay-cli --proxy http://127.0.0.1:8080 search telegram

# HTTPS proxy with authentication
gplay-cli download org.thoughtcrime.securesms --proxy https://user:pass@proxy.example.com:8443

# SOCKS5 proxy
gplay-cli --proxy socks5://127.0.0.1:1080 info org.thoughtcrime.securesms

# SOCKS5h proxy (remote DNS, e.g. Tor)
gplay-cli --proxy socks5h://127.0.0.1:9050 download org.thoughtcrime.securesms

# Interactive wizard through a proxy
gplay-cli --proxy socks5h://127.0.0.1:9050
```

When `--proxy` is omitted, `gplay-cli` automatically honors standard environment variables (`HTTP_PROXY`/`http_proxy`, `HTTPS_PROXY`/`https_proxy`, `ALL_PROXY`/`all_proxy`, and `NO_PROXY`/`no_proxy`):

```bash
ALL_PROXY=socks5h://127.0.0.1:9050 gplay-cli search signal
```

Passing `--proxy` overrides `HTTP_PROXY`, `HTTPS_PROXY`, and `ALL_PROXY`, while still respecting `NO_PROXY`/`no_proxy`.

##### Intercepting HTTPS Proxies (Caido, Burp Suite, mitmproxy, Corporate CAs)

`gplay-cli` trusts both Mozilla root certificates and your OS trust store (macOS Keychain, Windows Cert Store, Linux system CAs / `SSL_CERT_FILE`). For local HTTPS inspection proxies whose CA is not installed system-wide, pass `--ca-cert <PATH>` (PEM or DER) or `-k` / `--insecure`:

```bash
# Trust a custom CA certificate (PEM or DER, e.g. Caido or Burp CA)
gplay-cli --proxy http://127.0.0.1:8080 --ca-cert ./caido-ca.crt versions org.thoughtcrime.securesms

# Skip TLS verification for local inspection proxies
gplay-cli --proxy http://127.0.0.1:8080 -k search telegram
```


## Project References

`gplay-cli` is based on these projects:

- [AuroraStore](https://github.com/whyorean/AuroraStore)
- [YalpStore](https://github.com/yeriomin/YalpStore)
- [AppCrawler](https://github.com/Akdeniz/google-play-crawler)
- [Raccoon](https://github.com/onyxbits/raccoon4)
- [SAI](https://github.com/Aefyr/SAI)

---

## 📄 License

This project is licensed under the [MIT License](LICENSE).
