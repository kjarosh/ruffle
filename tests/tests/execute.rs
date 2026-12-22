//! Tests executing tests in Flash Player, using a mock Flash Player.
//!
//! See `src/bin/mock_flash_player.rs` for the scripts the mock runs instead
//! of SWFs.

#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use temp_dir::TempDir;

const MOCK_PLAYER: &str = env!("CARGO_BIN_EXE_mock_flash_player");

/// A directory with tests, players and a config listing them.
struct Harness {
    dir: TempDir,
}

impl Harness {
    fn new(config: &str) -> Self {
        let harness = Self {
            dir: TempDir::new().unwrap(),
        };
        fs::write(harness.config_path(), config).unwrap();
        fs::create_dir(harness.swfs_dir()).unwrap();
        harness
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn config_path(&self) -> PathBuf {
        self.path().join("flash_players.toml")
    }

    fn swfs_dir(&self) -> PathBuf {
        self.path().join("swfs")
    }

    /// Adds a test running the given mock player script.
    fn add_test(&self, name: &str, test_toml: &str, script: &str) {
        let dir = self.swfs_dir().join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("test.toml"), test_toml).unwrap();
        fs::write(dir.join("test.swf"), script).unwrap();
    }

    /// The saved output of a test, if any.
    fn read_output(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.swfs_dir().join(name).join("output.txt")).ok()
    }

    /// Adds the mock player at the given path, relative to the harness.
    fn add_player(&self, path: &str) {
        let path = self.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(MOCK_PLAYER, path).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tests"));
        command
            .arg("execute")
            .args(args)
            .current_dir(self.path())
            .env("LOCAL_RUFFLE_TESTS_SWFS_DIR", self.swfs_dir())
            .env("FLASH_PLAYERS_TEST_CONFIG", self.config_path())
            .env("FLASH_PLAYERS_WINE_PREFIX", self.path().join("wine"));
        command
    }

    fn execute(&self, args: &[&str]) -> Execution {
        Execution::run(self.command(args))
    }
}

struct Execution {
    stdout: String,
    stderr: String,
    duration: Duration,
}

impl Execution {
    fn run(mut command: Command) -> Self {
        let start = Instant::now();
        let output = command.output().unwrap();
        let duration = start.elapsed();
        let execution = Self {
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
            duration,
        };
        assert!(
            output.status.success(),
            "Execution failed ({}):\n{}",
            output.status,
            execution.stderr
        );
        execution
    }

    /// The output of the only test that ran.
    fn test_output(&self) -> &str {
        self.stdout
            .strip_prefix("Test output:\n")
            .and_then(|output| output.strip_suffix('\n'))
            .unwrap_or_else(|| panic!("Unexpected stdout:\n{}", self.stdout))
    }
}

/// A config entry for the mock player, given by its path.
fn player(version: u8, path: &str) -> String {
    format!("[[players]]\nversion = {version}\npath = {path:?}\nxvfb = false\n")
}

#[test]
fn output_is_only_saved_when_asked() {
    let harness = Harness::new(&player(32, MOCK_PLAYER));
    harness.add_test("traces", "", "trace hello\ntrace world\nexit");

    let execution = harness.execute(&["traces"]);
    assert_eq!(execution.test_output(), "hello\nworld\n");
    assert_eq!(harness.read_output("traces"), None);

    let execution = harness.execute(&["--save-output", "traces"]);
    assert_eq!(execution.test_output(), "hello\nworld\n");
    assert_eq!(harness.read_output("traces").unwrap(), "hello\nworld\n");
}

#[test]
fn warnings_are_logged_when_enabled() {
    let harness = Harness::new(&player(32, MOCK_PLAYER));
    let script = "warning oops\ntrace done\nexit";
    harness.add_test("warnings_enabled", "", script);
    harness.add_test("warnings_disabled", "log_warnings = false", script);

    let execution = harness.execute(&["warnings_enabled"]);
    assert_eq!(execution.test_output(), "Warning: oops\ndone\n");
    let execution = harness.execute(&["warnings_disabled"]);
    assert_eq!(execution.test_output(), "done\n");
}

#[test]
fn idle_time_counts_from_first_output() {
    let harness = Harness::new(&player(32, MOCK_PLAYER));
    harness.add_test("slow_start", "", "sleep 300\ntrace started\nexit");

    let execution = harness.execute(&["--max-idle", "0.1", "--max-duration", "60", "slow_start"]);
    assert_eq!(execution.test_output(), "started\n");
}

#[test]
fn idle_player_is_stopped() {
    let harness = Harness::new(&player(32, MOCK_PLAYER));
    harness.add_test("idle", "", "trace started");

    let execution = harness.execute(&["--max-idle", "0.1", "--max-duration", "60", "idle"]);
    assert_eq!(execution.test_output(), "started\n");
    assert!(execution.duration < Duration::from_secs(30));
}

#[test]
fn player_is_stopped_after_max_duration() {
    let harness = Harness::new(&player(32, MOCK_PLAYER));
    let script: String = (0..20).map(|i| format!("trace {i}\nsleep 100\n")).collect();
    harness.add_test("busy", "", &script);

    let execution = harness.execute(&["--max-idle", "60", "--max-duration", "0.5", "busy"]);
    let output = execution.test_output();
    assert!(output.starts_with("0\n"), "Unexpected output:\n{output}");
    assert!(!output.contains("19\n"), "Unexpected output:\n{output}");
    assert!(execution.duration < Duration::from_secs(30));
}

#[test]
fn exited_player_is_not_waited_for() {
    let harness = Harness::new(&player(32, MOCK_PLAYER));
    harness.add_test("exits", "", "trace done\nexit");

    let execution = harness.execute(&["--max-idle", "60", "--max-duration", "60", "exits"]);
    assert_eq!(execution.test_output(), "done\n");
    assert!(execution.duration < Duration::from_secs(30));
}

#[test]
fn concurrent_runs_are_isolated() {
    let harness = Harness::new(&player(32, MOCK_PLAYER));
    for name in ["first", "second"] {
        harness.add_test(
            name,
            "",
            &format!("env HOME\nsleep 200\ntrace {name}\nexit"),
        );
    }

    let runs: Vec<_> = ["first", "second"]
        .map(|name| {
            let command = harness.command(&[name]);
            std::thread::spawn(move || Execution::run(command))
        })
        .into_iter()
        .map(|run| run.join().unwrap())
        .collect();

    let outputs: Vec<_> = runs.iter().map(|run| run.test_output()).collect();
    let homes: Vec<_> = outputs
        .iter()
        .zip(["first", "second"])
        .map(|(output, name)| {
            let (home, trace) = output.split_once('\n').unwrap();
            assert_eq!(trace, format!("{name}\n"));
            home
        })
        .collect();
    assert_ne!(homes[0], homes[1]);
    for home in homes {
        assert_ne!(Some(home.into()), std::env::var_os("HOME"));
    }
}

#[test]
fn relative_player_path_is_relative_to_config() {
    let harness = Harness::new(&player(32, "players/relative"));
    harness.add_player("players/relative");
    harness.add_test("relative", "", "player\nexit");

    let mut command = harness.command(&["relative"]);
    command.current_dir(harness.swfs_dir());
    let execution = Execution::run(command);
    assert_eq!(execution.test_output(), "relative\n");
}

#[test]
fn bare_player_name_is_looked_up_in_path() {
    let harness = Harness::new(&player(32, "on_path"));
    harness.add_player("bin/on_path");
    harness.add_test("bare", "", "player\nexit");

    let mut paths = vec![harness.path().join("bin")];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let mut command = harness.command(&["bare"]);
    command.env("PATH", std::env::join_paths(paths).unwrap());
    let execution = Execution::run(command);
    assert_eq!(execution.test_output(), "on_path\n");
}

#[test]
fn player_is_chosen_by_version() {
    let harness = Harness::new(&[player(9, "players/fp9"), player(32, "players/fp32")].concat());
    harness.add_player("players/fp9");
    harness.add_player("players/fp32");
    harness.add_test("version_9", "[player_options]\nversion = 9", "player\nexit");
    harness.add_test("version_default", "", "player\nexit");

    let execution = harness.execute(&["version_9"]);
    assert_eq!(execution.test_output(), "fp9\n");
    let execution = harness.execute(&["version_default"]);
    assert_eq!(execution.test_output(), "fp32\n");
}

#[test]
fn player_is_chosen_by_platform() {
    // The Wine player is listed first, but never runs.
    let config = [
        player(32, "players/windows"),
        "wine = true\n".to_string(),
        player(32, "players/linux"),
    ]
    .concat();
    let harness = Harness::new(&config);
    harness.add_player("players/linux");
    harness.add_test(
        "platform_linux",
        "[player_options]\nplatform = \"linux\"",
        "player\nexit",
    );
    harness.add_test(
        "platform_macos",
        "[player_options]\nplatform = \"macos\"",
        "player\nexit",
    );

    let execution = harness.execute(&["platform_linux"]);
    assert_eq!(execution.test_output(), "linux\n");

    let execution = harness.execute(&["--skip-no-player", "platform_macos"]);
    assert_eq!(execution.stdout, "");
    assert!(
        execution
            .stderr
            .contains("because it requires player 32 for Macos"),
        "Unexpected stderr:\n{}",
        execution.stderr
    );
}
