//! Minimal freestanding runtime for the optional MSVC COFF codegen target.
//! Firmware supplies a fixed stack, with no Windows guard-page growth or SEH.
#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[unsafe(no_mangle)]
extern "C" fn __CxxFrameHandler3() -> ! {
    super::platform::abort()
}
// SAFETY: x64 ABI memory primitives. Preserve nonvolatile RSI and RDI.
// No call leaves the direction flag set, including an overlapping move.
core::arch::global_asm!(
    r#"
.text
.globl __chkstk
__chkstk:
 ret
.globl memset
memset:
 push rdi
 mov rdi,rcx
 mov r9,rcx
 mov rcx,r8
 mov eax,edx
 rep stosb
 mov rax,r9
 pop rdi
 ret
.globl memmove
memmove:
 cmp rcx,rdx
 jbe memcpy
 mov r9,r8
 mov rax,rcx
 test r9,r9
 jz 3f
2:
 dec r9
 mov r10b,[rdx+r9]
 mov [rcx+r9],r10b
 jne 2b
3:
 ret
.globl memcpy
memcpy:
 push rdi
 push rsi
 mov rax,rcx
 mov rdi,rcx
 mov rsi,rdx
 mov rcx,r8
 rep movsb
 pop rsi
 pop rdi
 ret
.globl memcmp
memcmp:
 xor eax,eax
 test r8,r8
 jz 5f
4:
 movzx eax,byte ptr [rcx]
 movzx r9d,byte ptr [rdx]
 sub eax,r9d
 jne 5f
 inc rcx
 inc rdx
 dec r8
 jne 4b
5:
 ret
"#
);
