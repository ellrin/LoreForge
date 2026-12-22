//! Explicit one-shot JSON handoff. Kept out of automatic fallback routes.
//! The caller supplies an empty, disposable working directory.
use serde_json::Value;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command};

pub async fn structured(
    dir: &Path,
    model: &str,
    prompt: &str,
    schema: &Value,
) -> Result<Value, String> {
    run(Path::new("codex"), dir, model, prompt, schema).await
}

async fn run(
    bin: &Path,
    dir: &Path,
    model: &str,
    prompt: &str,
    schema: &Value,
) -> Result<Value, String> {
    let io_error = || "無法啟動 Codex，請檢查 CLI 和暫存目錄".to_owned();
    if model.is_empty()
        || model.starts_with('-')
        || !model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
    {
        return Err("請提供有效的 Codex 模型 ID".into());
    }
    let dir = dir.canonicalize().map_err(|_| io_error())?;
    if dir.read_dir().map_err(|_| io_error())?.next().is_some() {
        return Err("Codex 只接受空白暫存目錄".into());
    }
    let mut file = std::fs::File::create_new(dir.join("schema.json")).map_err(|_| io_error())?;
    serde_json::to_writer(&mut file, schema).map_err(|_| io_error())?;
    drop(file);
    let mut cmd = Command::new(bin);
    cmd.env_clear();
    for key in ["HOME", "PATH", "LANG", "TMPDIR", "CODEX_HOME"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    let mut child = cmd
        .current_dir(&dir)
        .args([
            "exec",
            "--ephemeral",
            "--ignore-user-config",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--disable",
            "shell_tool",
            "--disable",
            "unified_exec",
            "--disable",
            "plugins",
            "--disable",
            "memories",
            "-c",
            "web_search=\"disabled\"",
            "--model",
            model,
            "--output-schema",
            "schema.json",
            "--output-last-message",
            "result.json",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| io_error())?;
    let status = tokio::time::timeout(Duration::from_secs(180), async {
        let mut stdin = child.stdin.take().ok_or_else(io_error)?;
        stdin
            .write_all(prompt.as_bytes())
            .await
            .map_err(|_| io_error())?;
        drop(stdin);
        child.wait().await.map_err(|_| io_error())
    })
    .await
    .map_err(|_| "Codex 逾時，沒有切換模型")??;
    if !status.success() {
        return Err("Codex 未完成，請檢查登入狀態、CLI 版本與模型權限".into());
    }
    let raw = std::fs::read(dir.join("result.json")).map_err(|_| "Codex 沒有輸出")?;
    let result = serde_json::from_slice(&raw).map_err(|_| "Codex 回覆不是 JSON")?;
    crate::json::validate(&result, schema).map_err(|_| "Codex 回覆不符合格式")?;
    Ok(result)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[tokio::test]
    async fn isolated_stdin_and_strict_schema() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("fake");
        fs::write(
            &bin,
            r#"#!/bin/sh
set -eu
case "$*" in *sample_input*) exit 1 ;; esac
test -f schema.json
test ! -e result.json
test "$(cat)" = sample_input
printf '{"ok":true}' > result.json
"#,
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        for (ty, ok) in [("boolean", true), ("integer", false)] {
            let tmp = tempfile::tempdir().unwrap();
            let schema = serde_json::json!({"type":"object","properties":{"ok":{"type":ty}},"required":["ok"]});
            assert_eq!(
                run(&bin, tmp.path(), "demo", "sample_input", &schema)
                    .await
                    .is_ok(),
                ok
            );
            assert!(
                run(&bin, tmp.path(), "demo", "sample_input", &schema)
                    .await
                    .is_err()
            );
        }
    }
}
