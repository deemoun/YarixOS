.global _start
.text
_start:
#ifdef __aarch64__
 mov x0, #1
 adr x1, msg
 mov x2, #12
 mov x8, #64
 svc #0
 mov x0, #0
 mov x8, #93
 svc #0
#else
 mov $1,%edi
 lea msg(%rip),%rsi
 mov $12,%edx
 mov $1,%eax
 syscall
 xor %edi,%edi
 mov $60,%eax
 syscall
#endif
msg: .ascii "Linux hello\n"
