use std::{
    fs,
    io::{ErrorKind, Write},
    sync::Barrier,
    thread,
};
use xplanet_renderer::output_file::write_new_atomically;

#[test]
fn racing_new_outputs_publish_one_complete_frame_without_overwriting() {
    let dir = std::env::temp_dir().join(format!("xp-atomic-output-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("frame.png");
    let ready = Barrier::new(2);
    let publish = |byte| {
        write_new_atomically(&path, |file| {
            file.write_all(&[byte; 128])?;
            ready.wait();
            Ok(())
        })
    };
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| publish(b'a'));
        let b = publish(b'b');
        (a.join().unwrap(), b)
    });
    let (winner, loser) = if a.is_ok() {
        (b'a', b)
    } else {
        assert!(b.is_ok(), "{a:?} / {b:?}");
        (b'b', a)
    };
    assert_eq!(loser.unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&path).unwrap(), vec![winner; 128]);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}
