use std::path::{Path, PathBuf};

/// Keep concurrent export tests isolated, including separate Cargo invocations.
pub struct ExportDir(PathBuf);

impl ExportDir {
    pub fn new() -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        std::fs::create_dir_all(base).expect("create Cargo test directory");
        let mut n = 0u64;
        loop {
            let dir = base.join(format!("sculta-export-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                Err(e) => panic!("create {}: {e}", dir.display()),
            }
        }
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for ExportDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
