use std::{
    io,
    process::{Command, Output},
};

/// A concurrent fork on Linux can briefly inherit a copied executable's
/// writable descriptor until exec closes it. Retry only that spawn error;
/// any exit status from the actual renderer is returned unchanged.
pub fn output_after_copy(command: &mut Command) -> io::Result<Output> {
    for _ in 0..10 {
        match command.output() {
            Err(error) if cfg!(target_os = "linux") && error.raw_os_error() == Some(26) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            result => return result,
        }
    }
    command.output()
}
