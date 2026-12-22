//! A mock of the Flash Player debugger for Linux, used to test executing
//! tests in Flash Player.
//!
//! Like Flash Player, it reads `mm.cfg` from `HOME`, writes its log to
//! `HOME/.macromedia/Flash_Player/Logs/flashlog.txt`, and keeps running until
//! it's killed.
//!
//! Instead of a SWF, it runs a script with one command per line:
//! - `trace <text>`: logs the text.
//! - `warning <text>`: logs a warning, when warnings are enabled.
//! - `sleep <ms>`: waits for the given number of milliseconds.
//! - `env <name>`: logs the value of an environment variable.
//! - `player`: logs the file name the player was run as.
//! - `exit`: exits.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Log {
    path: PathBuf,
    enabled: bool,
}

impl Log {
    fn write(&self, line: &str) {
        if !self.enabled {
            return;
        }
        fs::create_dir_all(self.path.parent().unwrap()).unwrap();
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }
}

fn main() {
    let mut args = std::env::args();
    let player = args.next().unwrap();
    let script = args.next().expect("Expected a script to run");

    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let mm_cfg = fs::read_to_string(home.join("mm.cfg")).unwrap_or_default();
    let mm_cfg: Vec<_> = mm_cfg.lines().collect();
    let log = Log {
        path: home.join(".macromedia/Flash_Player/Logs/flashlog.txt"),
        enabled: mm_cfg.contains(&"TraceOutputFileEnable=1"),
    };
    let warnings = mm_cfg.contains(&"ErrorReportingEnable=1");

    for line in fs::read_to_string(script).unwrap().lines() {
        let (command, arg) = line.split_once(' ').unwrap_or((line, ""));
        match command {
            "trace" => log.write(arg),
            "warning" => {
                if warnings {
                    log.write(&format!("Warning: {arg}"));
                }
            }
            "sleep" => std::thread::sleep(Duration::from_millis(arg.parse().unwrap())),
            "env" => log.write(&std::env::var(arg).unwrap_or_default()),
            "player" => log.write(&Path::new(&player).file_name().unwrap().to_string_lossy()),
            "exit" => return,
            _ => panic!("Unknown command: {line}"),
        }
    }

    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
