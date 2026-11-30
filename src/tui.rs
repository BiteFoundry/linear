//! Interactive TUI entrypoint stub (full 60fps List/Kanban TUI lands in Wave L-3).

use anyhow::Result;
use serde_json::json;

use crate::config::AppConfig;

/// Launches the Linear TUI (Wave L-2 stub ready for Wave L-3 replacement).
pub async fn run_tui(_cfg: &AppConfig, demo: bool, json_mode: bool) -> Result<()> {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "name": "linear",
                "version": env!("CARGO_PKG_VERSION"),
                "demo": demo,
                "tui": "planned_wave_l3",
                "hint": "Interactive TUI launches in Wave L-3. Run `linear --demo issues list`, `linear serve`, `linear mcp`, or `linear --help`."
            }))?
        );
    } else {
        println!(
            "linear {} — interactive TUI arrives in Wave L-3{}.",
            env!("CARGO_PKG_VERSION"),
            if demo { " (demo mode)" } else { "" }
        );
        println!("Try: `linear --demo issues list`, `linear --demo search ENG-12`, `linear serve`, `linear mcp`, or `linear --help`.");
    }
    Ok(())
}
