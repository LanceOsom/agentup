#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

/// A fresh directory under the system temp folder, removed on drop.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new() -> Temp {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "agentup-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fake_binary() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        // Cargo's scratch folder, so repeated runs do not pile up in the system temp.
        let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("fake-{}.exe", env!("CARGO_CRATE_NAME")));
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let status = std::process::Command::new(rustc)
            .arg("--edition=2021")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fakes/fakecli.rs"))
            .arg("-o")
            .arg(&out)
            .status()
            .expect("rustc");
        assert!(status.success(), "fake CLI did not compile");
        out
    })
}

/// Puts a fake program at `path` with the given `key=value` state.
pub fn fake(path: &Path, state: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(fake_binary(), path).unwrap();
    std::fs::write(path.with_extension("state"), state).unwrap();
}

pub fn calls(path: &Path) -> String {
    std::fs::read_to_string(path.with_extension("calls")).unwrap_or_default()
}
