use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictingProcess {
    pub name: String,
    pub pid: u32,
}

fn parse_csv_first_two_fields(line: &str) -> Option<(String, u32)> {
    let trimmed = line.trim();
    if !trimmed.starts_with('"') {
        return None;
    }
    let rest = &trimmed[1..];
    let (name, after_name) = rest.split_once("\",\"")?;
    let (pid_str, _) = after_name.split_once('"')?;
    let pid = pid_str.trim().parse::<u32>().ok()?;
    Some((name.to_string(), pid))
}

pub fn detect_conflicting_processes_from_csv(
    csv_output: &str,
    allowed_pids: &[u32],
) -> Vec<ConflictingProcess> {
    let mut found = Vec::new();
    for line in csv_output.lines() {
        let Some((name, pid)) = parse_csv_first_two_fields(line) else {
            continue;
        };
        if allowed_pids.contains(&pid) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower == "tiktok live studio.exe" || lower == "mediasdk_server.exe" {
            found.push(ConflictingProcess { name, pid });
        }
    }
    found
}

pub fn check_no_conflicting_tiktok_studio(allowed_pids: &[u32]) -> Result<(), String> {
    let mut cmd = Command::new("tasklist");
    crate::hide_console_window(&mut cmd);
    let output = cmd
        .args(["/FO", "CSV", "/NH"])
        .output()
        .map_err(|e| format!("Failed to query running Windows processes: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let conflicts = detect_conflicting_processes_from_csv(&text, allowed_pids);
    if conflicts.is_empty() {
        return Ok(());
    }
    let desc = conflicts
        .iter()
        .map(|c| format!("{} (PID {})", c.name, c.pid))
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "Close the original TikTok LIVE Studio application first so GPU hooks and session cookies do not conflict: {desc}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_foreign_tiktok_studio_and_mediasdk_processes_ignoring_our_own_pids() {
        let sample = "\"explorer.exe\",\"1200\",\"Console\",\"1\",\"90,000 K\"\r\n\
                      \"TikTok LIVE Studio.exe\",\"4455\",\"Console\",\"1\",\"420,000 K\"\r\n\
                      \"MediaSDK_Server.exe\",\"8899\",\"Console\",\"1\",\"110,000 K\"\r\n\
                      \"TikTok LIVE Studio.exe\",\"9999\",\"Console\",\"1\",\"55,000 K\"\r\n";
        let conflicts = detect_conflicting_processes_from_csv(sample, &[9999]);
        assert_eq!(
            conflicts,
            vec![
                ConflictingProcess {
                    name: "TikTok LIVE Studio.exe".into(),
                    pid: 4455
                },
                ConflictingProcess {
                    name: "MediaSDK_Server.exe".into(),
                    pid: 8899
                },
            ]
        );
    }
}
