use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "gplay-cli",
    author = "vichhka-git",
    version,
    about = "Fast, standalone Google Play Store APK downloader & installer in Rust",
    long_about = "gplay-cli allows searching, listing versions, and downloading authentic, original Google Play Store APKs without needing a Google sign-in. Supports standalone APKs, split APK bundles (.apks), and direct one-click ADB installation."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Verbose output mode
    #[arg(short, long, global = true)]
    pub verbose: bool,

    /// Proxy URL for all network traffic (supports http://, https://, socks5://, socks5h://)
    #[arg(long, global = true, value_name = "URL")]
    pub proxy: Option<String>,

    /// Path to a custom CA certificate file (PEM or DER) to trust (e.g. Caido, Burp, mitmproxy)
    #[arg(long, global = true, value_name = "PATH")]
    pub ca_cert: Option<PathBuf>,

    /// Skip TLS certificate verification (insecure; useful for local HTTPS inspection proxies)
    #[arg(short = 'k', long, global = true)]
    pub insecure: bool,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Search for applications on Google Play Store
    Search(SearchArgs),

    /// Display details of an app
    Info(InfoArgs),

    /// List available historical versions and version codes
    Versions(VersionsArgs),

    /// Download APK for an app (e.g. gplay download <pkg> [version])
    Download(DownloadArgs),

    /// Download and/or install an app or APK file directly via ADB
    Install(InstallArgs),

    /// Manage authentication sessions
    Auth(AuthArgs),

    /// Launch the interactive search and download wizard
    Interactive,
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    /// Search query (app name or keywords)
    pub query: String,

    /// Maximum number of search results to display
    #[arg(short, long, default_value_t = 15)]
    pub limit: usize,
}

#[derive(Args, Debug)]
pub struct InfoArgs {
    /// Package name (e.g. org.thoughtcrime.securesms)
    pub package_name: String,
}

#[derive(Args, Debug)]
pub struct VersionsArgs {
    /// Package name (e.g. org.thoughtcrime.securesms)
    pub package_name: String,
}

#[derive(Args, Debug)]
pub struct DownloadArgs {
    /// Package name (e.g. org.thoughtcrime.securesms)
    pub package_name: String,

    /// Target version name or code (e.g. 8.22.2, 173301, or latest)
    pub version: Option<String>,

    /// Target version name or code via flag (e.g. --version 8.22.2)
    #[arg(long = "version")]
    pub version_flag: Option<String>,

    /// Output directory (defaults to current directory)
    #[arg(short, long, default_value = ".")]
    pub output_dir: PathBuf,

    /// Do not create a .apks bundle archive for split APKs
    #[arg(long)]
    pub no_bundle: bool,

    /// Do not download; write an aria2 input file instead (use `-` for stdout).
    /// Run it with `aria2c -i <FILE>`. Google Play URLs expire, so start soon.
    #[arg(long, value_name = "FILE", conflicts_with = "aria2_rpc")]
    pub aria2_input: Option<PathBuf>,

    /// Do not download; submit the files to a running aria2 over JSON-RPC
    #[arg(
        long,
        value_name = "URL",
        num_args = 0..=1,
        default_missing_value = "http://localhost:6800/jsonrpc"
    )]
    pub aria2_rpc: Option<String>,

    /// aria2 RPC secret (--rpc-secret). Falls back to the ARIA2_SECRET env var
    #[arg(long, value_name = "TOKEN", requires = "aria2_rpc")]
    pub aria2_secret: Option<String>,
}

impl DownloadArgs {
    pub fn requested_version(&self) -> Option<&str> {
        self.version_flag.as_deref().or(self.version.as_deref())
    }
}

#[derive(Args, Debug)]
pub struct InstallArgs {
    /// Target package name (to download & install) OR local path to .apk / .apks / folder of splits
    pub target: String,

    /// Target version name or code (if target is a package name)
    pub version: Option<String>,

    /// Target version name or code via flag
    #[arg(long = "version")]
    pub version_flag: Option<String>,

    /// Output directory for downloaded files (defaults to current directory)
    #[arg(short, long, default_value = ".")]
    pub output_dir: PathBuf,

    /// Specific ADB device serial (optional)
    #[arg(short = 's', long)]
    pub device: Option<String>,
}

impl InstallArgs {
    pub fn requested_version(&self) -> Option<&str> {
        self.version_flag.as_deref().or(self.version.as_deref())
    }
}

#[derive(Args, Debug)]
pub struct AuthArgs {
    #[command(subcommand)]
    pub action: AuthAction,
}

#[derive(Subcommand, Debug)]
pub enum AuthAction {
    /// Show current cached session status
    Status,

    /// Log in with your custom Google Account (interactive browser / token login)
    Login(LoginArgs),

    /// Force refresh and obtain a new anonymous session token (for anonymous sessions)
    Refresh,

    /// Clear cached session
    Logout,
}

#[derive(Args, Debug)]
pub struct LoginArgs {
    /// Google email address (optional, prompted interactively if omitted)
    #[arg(short, long)]
    pub email: Option<String>,

    /// Google auth token or OAuth token (optional, prompted interactively or opened in browser)
    #[arg(short, long)]
    pub token: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_global_proxy_before_subcommand() {
        let cli = Cli::try_parse_from([
            "gplay-cli",
            "--proxy",
            "socks5h://127.0.0.1:9050",
            "search",
            "telegram",
        ])
        .expect("expected --proxy before subcommand to parse");
        assert_eq!(cli.proxy.as_deref(), Some("socks5h://127.0.0.1:9050"));
    }

    #[test]
    fn parses_global_proxy_after_subcommand() {
        let cli = Cli::try_parse_from([
            "gplay-cli",
            "download",
            "org.thoughtcrime.securesms",
            "--proxy",
            "http://127.0.0.1:8080",
        ])
        .expect("expected --proxy after subcommand to parse");
        assert_eq!(cli.proxy.as_deref(), Some("http://127.0.0.1:8080"));
    }

    #[test]
    fn parses_global_proxy_for_interactive_mode() {
        let cli = Cli::try_parse_from(["gplay-cli", "--proxy", "https://proxy.example:8443"])
            .expect("expected --proxy without subcommand to parse");
        assert!(cli.command.is_none());
        assert_eq!(cli.proxy.as_deref(), Some("https://proxy.example:8443"));
    }

    #[test]
    fn proxy_defaults_to_none_when_omitted() {
        let cli = Cli::try_parse_from(["gplay-cli", "info", "org.thoughtcrime.securesms"])
            .expect("expected command without --proxy to parse");
        assert_eq!(cli.proxy, None);
        assert_eq!(cli.ca_cert, None);
        assert!(!cli.insecure);
    }

    fn download_args(argv: &[&str]) -> DownloadArgs {
        match Cli::try_parse_from(argv)
            .expect("expected download to parse")
            .command
        {
            Some(Commands::Download(a)) => a,
            other => panic!("expected download command, got {:?}", other),
        }
    }

    #[test]
    fn parses_aria2_rpc_with_default_endpoint() {
        let a = download_args(&["gplay-cli", "download", "com.example", "--aria2-rpc"]);
        assert_eq!(
            a.aria2_rpc.as_deref(),
            Some("http://localhost:6800/jsonrpc")
        );
        assert_eq!(a.aria2_input, None);
    }

    #[test]
    fn parses_aria2_rpc_with_custom_endpoint_and_secret() {
        let a = download_args(&[
            "gplay-cli",
            "download",
            "com.example",
            "1.0",
            "--aria2-rpc",
            "http://nas:6800/jsonrpc",
            "--aria2-secret",
            "tok",
        ]);
        assert_eq!(a.requested_version(), Some("1.0"));
        assert_eq!(a.aria2_rpc.as_deref(), Some("http://nas:6800/jsonrpc"));
        assert_eq!(a.aria2_secret.as_deref(), Some("tok"));
    }

    #[test]
    fn parses_aria2_input_and_rejects_combination_with_rpc() {
        let a = download_args(&["gplay-cli", "download", "com.example", "--aria2-input", "-"]);
        assert_eq!(a.aria2_input, Some(PathBuf::from("-")));

        assert!(Cli::try_parse_from([
            "gplay-cli",
            "download",
            "com.example",
            "--aria2-input",
            "x.txt",
            "--aria2-rpc",
        ])
        .is_err());
    }

    #[test]
    fn parses_ca_cert_and_insecure_flags_globally() {
        let before = Cli::try_parse_from([
            "gplay-cli",
            "--proxy",
            "http://127.0.0.1:8080",
            "--ca-cert",
            "/tmp/caido.crt",
            "-k",
            "versions",
            "org.thoughtcrime.securesms",
        ])
        .expect("expected --ca-cert and -k before subcommand to parse");
        assert_eq!(before.ca_cert, Some(PathBuf::from("/tmp/caido.crt")));
        assert!(before.insecure);

        let after = Cli::try_parse_from([
            "gplay-cli",
            "search",
            "telegram",
            "--proxy",
            "http://127.0.0.1:8080",
            "--ca-cert",
            "/tmp/caido.der",
            "--insecure",
        ])
        .expect("expected --ca-cert and --insecure after subcommand to parse");
        assert_eq!(after.ca_cert, Some(PathBuf::from("/tmp/caido.der")));
        assert!(after.insecure);
    }
}
