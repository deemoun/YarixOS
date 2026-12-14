use crate::{Test, check};
use yarixos_rt::{
    process::Command,
    session::capture,
    time::{Duration, Instant},
};
pub static TESTS: &[Test] = &[Test {
    name: "w16::chain",
    f: chain,
}];
fn chain() {
    let c = capture(
        Command::new("/bin/w16run").arg("/examples/w16/chain.exe"),
        b"",
        1024,
        Some(Instant::after(Duration::from_secs(5))),
    )
    .unwrap();
    check!(
        !c.timed_out && c.code == 46,
        "W16Run code {}: {:?}",
        c.code,
        c.output
    );
}
