//! Run against the kernel parser and interpreter with synthetic EC operands.
const UNKNOWN: u32 = u32::MAX;
#[path = "../../kernel/src/arch/x86_64/battery/objects.rs"]
mod objects;
use objects::{integer, numbers, package};
#[path = "../../kernel/src/arch/x86_64/battery/aml.rs"]
mod aml;

fn body() -> Vec<u8> {
    // OperationRegion(ECRG, EmbeddedControl, 32, 2)
    // Field(ECRG, ByteAcc, NoLock, Preserve) { REMN,16 }
    // Store(REMN, Index(BSTA,2)); Return(BSTA)
    let mut b = b"\x5b\x80ECRG\x03\x0a\x20\x0a\x02\x5b\x81\x0bECRG\x01REMN\x10".to_vec();
    b.extend(b"\x08BSTA\x12\x06\x04\x01\x00\x00\x00");
    b.extend(b"\x14\x18_BST\x00\x70REMN\x88BSTA\x0a\x02\x00\xa4BSTA");
    b
}
#[test]
fn suspend_and_resume_word() {
    let b = body();
    let p = aml::Program::compile(&b).unwrap();
    assert!(matches!(p.run(0, &|_| None), Some(aml::Result::Read(32))));
    assert!(matches!(
        p.run(0, &|addr| (addr == 32).then_some(0x34)),
        Some(aml::Result::Read(33))
    ));
    assert!(matches!(
        p.run(0, &|addr| Some(if addr == 32 { 0x34 } else { 0x12 })),
        Some(aml::Result::Done([1, 0, 0x1234, 0]))
    ));
}
#[test]
fn refuse_partial_methods_out_of_range_fields_and_writes() {
    let mut b = body();
    for n in 0..b.len() {
        assert!(aml::Program::compile(&b[..n]).is_none());
    }
    b[8] = 255;
    assert!(aml::Program::compile(&b).is_none());
    let mut b = body();
    let index = b.iter().position(|v| *v == 0x88).unwrap();
    b[index..index + 4].copy_from_slice(b"REMN");
    assert!(aml::Program::compile(&b).is_none());
}
