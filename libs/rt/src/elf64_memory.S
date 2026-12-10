// SAFETY: System V ABI. The caller supplies valid memory spans.
.text
.global memcpy, memmove, memset, memcmp, bcmp
memcpy:
 mov rax,rdi
 mov rcx,rdx
 rep movsb
 ret
memmove:
 cmp rdi,rsi
 jbe memcpy
 test rdx,rdx
 jz memcpy
 mov rax,rdi
 lea rdi,[rdi+rdx-1]
 lea rsi,[rsi+rdx-1]
 mov rcx,rdx
 std
 rep movsb
 cld
 ret
memset:
 mov r8,rdi
 mov eax,esi
 mov rcx,rdx
 rep stosb
 mov rax,r8
 ret
memcmp:
bcmp:
 xor eax,eax
 test rdx,rdx
 jz 2f
1:
 movzx eax,byte ptr [rdi]
 movzx ecx,byte ptr [rsi]
 sub eax,ecx
 jnz 2f
 inc rsi
 inc rdi
 dec rdx
 jnz 1b
2: ret
// The freestanding binary uses panic=abort. Hosted core may reference
// unwind landing pads even though unwinding is unavailable.
.weak _Unwind_Resume
.global rust_eh_personality
_Unwind_Resume:
rust_eh_personality:
 ud2
