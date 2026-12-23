//! Hand off Google Play download URLs to aria2, either by writing an aria2
//! input file (`aria2c -i <file>`) or by submitting tasks over aria2 JSON-RPC.

use crate::models::{AppDelivery, PlayDownloadFile};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One aria2 download task: a URL plus target directory and file name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aria2Task {
    pub url: String,
    pub dir: String,
    pub out: String,
}

/// Build aria2 tasks for a delivery.
///
/// Split deliveries go into `<output_dir>/<pkg>_<ver>/` keeping the original
/// split file names (same layout as the built-in downloader). A standalone
/// APK is saved as `<output_dir>/<pkg>_<ver>.apk`.
pub fn build_tasks(delivery: &AppDelivery, output_dir: &Path, ver_tag: &str) -> Vec<Aria2Task> {
    let pkg = &delivery.package_name;
    if delivery.split_files.is_empty() {
        return vec![task(
            &delivery.base_file,
            output_dir,
            format!("{}_{}.apk", pkg, ver_tag),
        )];
    }

    let app_folder = output_dir.join(format!("{}_{}", pkg, ver_tag));
    std::iter::once(&delivery.base_file)
        .chain(delivery.split_files.iter())
        .map(|f| task(f, &app_folder, f.name.clone()))
        .collect()
}

fn task(file: &PlayDownloadFile, dir: &Path, out: String) -> Aria2Task {
    Aria2Task {
        url: file.download_url.clone(),
        dir: dir.to_string_lossy().into_owned(),
        out,
    }
}

/// Resolve a relative output directory against the current working directory,
/// so the tasks still point at the right place when aria2 runs elsewhere.
pub fn absolute_dir(dir: &Path) -> PathBuf {
    if dir.is_absolute() {
        return dir.to_path_buf();
    }
    match std::env::current_dir() {
        Ok(cwd) => {
            let joined = cwd.join(dir);
            // Drop "./" components for readability; keep ".." as-is.
            joined
                .components()
                .filter(|c| !matches!(c, std::path::Component::CurDir))
                .collect()
        }
        Err(_) => dir.to_path_buf(),
    }
}

/// Render tasks in aria2 input-file format (see `aria2c --input-file`).
pub fn render_input_file(tasks: &[Aria2Task], all_proxy: Option<&str>) -> String {
    let mut s = String::new();
    for t in tasks {
        s.push_str(&t.url);
        s.push('\n');
        s.push_str(&format!("  dir={}\n", t.dir));
        s.push_str(&format!("  out={}\n", t.out));
        if let Some(p) = all_proxy {
            s.push_str(&format!("  all-proxy={}\n", p));
        }
    }
    s
}

/// aria2 only supports HTTP(S) proxies. Returns the proxy URL to forward to
/// aria2, or `None` (with the reason) when it cannot be forwarded.
pub fn forwardable_proxy(proxy_url: Option<&str>) -> std::result::Result<Option<String>, String> {
    match proxy_url {
        None => Ok(None),
        Some(u) => {
            let lower = u.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                Ok(Some(u.to_string()))
            } else {
                Err(format!(
                    "aria2 does not support proxy scheme of '{}'; configure aria2's own proxy if needed",
                    u
                ))
            }
        }
    }
}

/// Minimal aria2 JSON-RPC client (`aria2.addUri`).
pub struct Aria2Rpc {
    client: reqwest::Client,
    endpoint: String,
    secret: Option<String>,
}

impl Aria2Rpc {
    pub fn new(endpoint: &str, secret: Option<String>) -> Result<Self> {
        // The RPC endpoint is usually local; never route it through the
        // Google Play proxy or environment proxies.
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(30))
            .build()
            .context("Failed to build aria2 RPC client")?;
        Ok(Self {
            client,
            endpoint: endpoint.to_string(),
            secret: secret.filter(|s| !s.is_empty()),
        })
    }

    /// Build the JSON-RPC request body for `aria2.addUri`.
    pub fn add_uri_request(&self, id: usize, t: &Aria2Task, all_proxy: Option<&str>) -> Value {
        let mut options = json!({ "dir": t.dir, "out": t.out });
        if let Some(p) = all_proxy {
            options["all-proxy"] = json!(p);
        }
        let mut params = Vec::new();
        if let Some(ref s) = self.secret {
            params.push(json!(format!("token:{}", s)));
        }
        params.push(json!([t.url]));
        params.push(options);
        json!({
            "jsonrpc": "2.0",
            "id": format!("gplay-cli-{}", id),
            "method": "aria2.addUri",
            "params": params,
        })
    }

    /// Submit all tasks; returns the aria2 GID of each task in order.
    pub async fn add_tasks(
        &self,
        tasks: &[Aria2Task],
        all_proxy: Option<&str>,
    ) -> Result<Vec<String>> {
        let mut gids = Vec::with_capacity(tasks.len());
        for (i, t) in tasks.iter().enumerate() {
            let body = self.add_uri_request(i, t, all_proxy);
            let resp = self
                .client
                .post(&self.endpoint)
                .json(&body)
                .send()
                .await
                .with_context(|| format!("Failed to reach aria2 RPC at {}", self.endpoint))?;
            let status = resp.status();
            let value: Value = resp
                .json()
                .await
                .with_context(|| format!("aria2 RPC returned non-JSON (HTTP {})", status))?;
            if let Some(err) = value.get("error") {
                return Err(anyhow::anyhow!(
                    "aria2 rejected task for {}: {}",
                    t.out,
                    err.get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown error")
                ));
            }
            let gid = value
                .get("result")
                .and_then(Value::as_str)
                .context("aria2 RPC response missing 'result' GID")?;
            gids.push(gid.to_string());
        }
        Ok(gids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::DownloadFileType;

    fn file(name: &str, url: &str) -> PlayDownloadFile {
        PlayDownloadFile {
            name: name.to_string(),
            file_type: DownloadFileType::BaseApk,
            size_bytes: 1,
            download_url: url.to_string(),
            sha1: None,
            sha256: None,
        }
    }

    fn delivery(splits: Vec<PlayDownloadFile>) -> AppDelivery {
        AppDelivery {
            package_name: "com.example".to_string(),
            version_code: 7,
            total_size: 1,
            base_file: file("com.example_7_base.apk", "https://cdn/base"),
            split_files: splits,
        }
    }

    #[test]
    fn standalone_apk_uses_final_name() {
        let tasks = build_tasks(&delivery(vec![]), Path::new("/out"), "1.0");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].out, "com.example_1.0.apk");
        assert_eq!(Path::new(&tasks[0].dir), Path::new("/out"));
    }

    #[test]
    fn splits_go_into_app_folder() {
        let d = delivery(vec![file(
            "com.example_7_config.arm64.apk",
            "https://cdn/s1",
        )]);
        let tasks = build_tasks(&d, Path::new("/out"), "1.0");
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[1].url, "https://cdn/s1");
        assert_eq!(tasks[1].out, "com.example_7_config.arm64.apk");
        assert_eq!(Path::new(&tasks[1].dir), Path::new("/out/com.example_1.0"));
    }

    #[test]
    fn renders_input_file() {
        let tasks = vec![Aria2Task {
            url: "https://cdn/a".into(),
            dir: "/out".into(),
            out: "a.apk".into(),
        }];
        assert_eq!(
            render_input_file(&tasks, Some("http://p:8080")),
            "https://cdn/a\n  dir=/out\n  out=a.apk\n  all-proxy=http://p:8080\n"
        );
    }

    #[test]
    fn only_http_proxies_are_forwarded() {
        assert_eq!(forwardable_proxy(None), Ok(None));
        assert_eq!(
            forwardable_proxy(Some("http://p:1")),
            Ok(Some("http://p:1".to_string()))
        );
        assert!(forwardable_proxy(Some("socks5h://p:1")).is_err());
    }

    #[test]
    fn rpc_request_includes_token_when_secret_set() {
        let rpc = Aria2Rpc::new("http://localhost:6800/jsonrpc", Some("s3cret".into())).unwrap();
        let t = Aria2Task {
            url: "https://cdn/a".into(),
            dir: "/out".into(),
            out: "a.apk".into(),
        };
        let body = rpc.add_uri_request(0, &t, None);
        assert_eq!(body["method"], "aria2.addUri");
        assert_eq!(body["params"][0], "token:s3cret");
        assert_eq!(body["params"][1][0], "https://cdn/a");
        assert_eq!(body["params"][2]["out"], "a.apk");

        let rpc = Aria2Rpc::new("http://localhost:6800/jsonrpc", None).unwrap();
        let body = rpc.add_uri_request(0, &t, None);
        assert_eq!(body["params"][0][0], "https://cdn/a");
    }
}
