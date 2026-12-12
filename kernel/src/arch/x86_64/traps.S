// SAFETY: selected only for the long-mode kernel, with exclusive ownership
// of descriptor tables. The stack layout matches Frame in tasks.rs.
.text
.globl native_enter
native_enter:
 cli
 clts
 mov rax,cr0
 or eax,0x10022
 and rax,-5
 mov cr0,rax
 mov rax,cr4
 or eax,0x600
 mov cr4,rax
 fxrstor64 [r8]
 mov r8,rcx
 mov r9,rdx
 mov ecx,0xc0000080
 rdmsr
 and eax,-2 // SCE off: Linux SYSCALL is dispatched from the user #UD frame.
 or eax,0x800
 wrmsr
 mov ax,16
 mov ds,ax
 mov es,ax
 mov ss,ax
 mov rsp,r9
 mov cr3,r8
 jmp restore
// Save caller-saved registers and SIMD across the Rust IRQ handler.
.globl keyboard_irq
keyboard_irq:
 push rax
 mov al,0
 jmp ps2_gate
.globl mouse_irq
mouse_irq:
 push rax
 mov al,1
ps2_gate:
 push rdx
 lea rdx,[rip+ps2_interrupt]
 jmp device_gate
.globl spurious_irq
spurious_irq:
 iretq
.globl xhci_irq
xhci_irq:
 push rax
 mov al,2
 push rdx
 lea rdx,[rip+xhci_interrupt]
 jmp device_gate
.globl pci_irq
pci_irq:
 push rax
 mov al,1
 jmp pci_gate
.globl pci_master_irq
pci_master_irq:
 push rax
 mov al,0
pci_gate:
 push rdx
 lea rdx,[rip+pci_interrupt]
device_gate:
 push rax
 push rcx
 push rdx
 push rsi
 push rdi
 push r8
 push r9
 push r10
 push r11
 push r12
 mov r12,rsp
 and rsp,-16
 sub rsp,512
 fxsave64 [rsp]
 cld
 call rdx
 fxrstor64 [rsp]
 mov rsp,r12
 pop r12
 pop r11
 pop r10
 pop r9
 pop r8
 pop rdi
 pop rsi
 pop rdx
 pop rcx
 pop rax
 cmp al,2
 je 7f
 test al,al
 mov al,0x20
 jz 6f
 out 0xa0,al
6: out 0x20,al
7: pop rdx
 pop rax
 iretq
.globl serial_irq
serial_irq:
 push rax
 push rdx
 mov dx,0x3fa
 in al,dx
 mov al,0x20
 out 0x20,al
 pop rdx
 pop rax
 iretq
.globl legacy_irq
legacy_irq:
 test byte ptr [rsp+8],3
 jnz 5f
 inc qword ptr [rip+NESTED_TICKS]
 push rax
 mov al,0x20
 out 0x20,al
 pop rax
 iretq
5:
 push 0
 push 32
 jmp capture
.globl syscall_gate
syscall_gate:
 push 0
 push 128
 jmp capture
.globl invalid_opcode
invalid_opcode:
 push 0
 push 6
 jmp capture
.globl general_fault
general_fault:
 push 13
 jmp capture
.globl page_fault
page_fault:
 push 14
 jmp capture
.globl double_fault
double_fault:
 push 8
 jmp capture
.globl default_fault
default_fault:
 cli
 mov al,33
 out 0xe9,al
1: hlt
 jmp 1b
capture:
 cld
 push rax
 push rcx
 push rdx
 push rbx
 push rbp
 push rsi
 push rdi
 push r8
 push r9
 push r10
 push r11
 push r12
 push r13
 push r14
 push r15
 mov rdi,rsp
 mov r12,rsp
 and rsp,-16
 sub rsp,512
 fxsave64 [rsp]
 mov rsi,rsp
 call native_trap
 fxrstor64 [rsp]
 mov rsp,r12
 mov cr3,rax
restore:
 pop r15
 pop r14
 pop r13
 pop r12
 pop r11
 pop r10
 pop r9
 pop r8
 pop rdi
 pop rsi
 pop rbp
 pop rbx
 pop rdx
 pop rcx
 pop rax
 add rsp,16
 iretq
// The two preemption workloads use the same virtual stack address. Each
// verifies its own stack across switches through a timer interrupt.
.globl program_start
program_start:
 cmp edi,5
 jne 4f
 mov byte ptr [rip+program_start],0
4: push rdi
 mov eax,{nop}
 int 0x80
 test rax,rax
 jnz 3f
2:
 mov eax,{clock}
 int 0x80
 cmp rax,50000000
 jb 2b
 pop rax
 cmp rax,rdi
 jne 3f
 xor edi,edi
 mov eax,{exit}
 int 0x80
3: ud2
.globl program_end
program_end:
