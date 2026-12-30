use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use xplanet_renderer::output_file::write_atomically;

struct Scratch(PathBuf);
impl Scratch {
    fn new(case: &str) -> Self {
        let p = std::env::temp_dir().join(format!("xplanet-output-{}-{case}", std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn root(&self) -> &Path {
        &self.0
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn encode_failure_retains_old_file_and_cleans_stage() {
    let dir = Scratch::new("failure");
    let path = dir.root().join("out.png");
    fs::write(&path, b"previous").unwrap();
    let result = write_atomically(&path, |file| {
        file.write_all(b"partial")?;
        Err(io::Error::other("encode failed"))
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&path).unwrap(), b"previous");
    assert_eq!(fs::read_dir(dir.root()).unwrap().count(), 1);
    write_atomically(&path, |file| file.write_all(b"complete")).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"complete");
}

#[test]
fn concurrent_new_destination_is_not_overwritten() {
    let dir = Scratch::new("race");
    let path = dir.root().join("out.png");
    let result = write_atomically(&path, |file| {
        fs::write(&path, b"competing writer")?;
        file.write_all(b"complete")
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&path).unwrap(), b"competing writer");
}

#[test]
fn replacing_existing_destination_refuses_a_competing_replacement() {
    let dir = Scratch::new("replace-race");
    let path = dir.root().join("out.png");
    let rival = dir.root().join("rival");
    fs::write(&path, b"previous").unwrap();
    // Distinct file identity even if the filesystem aggressively reuses inodes.
    fs::write(&rival, b"competing writer").unwrap();
    let result = write_atomically(&path, |file| {
        fs::remove_file(&path)?;
        fs::rename(&rival, &path)?;
        file.write_all(b"complete")
    });
    let error = result.unwrap_err();
    assert!(
        error.to_string().contains("changed during encoding"),
        "{error}"
    );
    assert_eq!(fs::read(&path).unwrap(), b"competing writer");
    assert_eq!(fs::read_dir(dir.root()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn symlink_output_is_refused_without_writing_its_target() {
    let dir = Scratch::new("symlink");
    let path = dir.root().join("out.png");
    let target = dir.root().join("target");
    fs::write(&target, b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(write_atomically(&path, |file| file.write_all(b"wrong")).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
    assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
}
