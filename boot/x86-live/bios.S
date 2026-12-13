// SAFETY: BIOS starts this sector at physical 7c00 or loads the optical
// entry at 8000. All real-mode scratch and paging structures are below 640K.
.intel_syntax noprefix
.code16
.text
start:
 cli
 xor ax,ax
 mov ds,ax
 mov ss,ax
 mov sp,0x7c00
 sti
 mov si,offset packet
 push dx
 mov ah,0x42
 int 0x13
 pop dx
 jc fail
 .byte 0xea
 .word 0x8005,0
.balign 4
packet: .byte 16,0
 .word 4,0x8000,0
 .quad 128
fail:
 mov ax,0xe21
 int 0x10
 cli
1: hlt
 jmp 1b
.org 1024
 // El Torito entry, optical sectors are 2048 bytes.
 mov bx,16
 .byte 0xeb,3 // skip disk sector count
 mov bx,64
setup:
 cli
 xor ax,ax
 mov ds,ax
 mov es,ax
 mov ss,ax
 mov sp,0x7c00
 cld
 sti
 mov [count],bx
 mov [drive],dl
#if NATIVE
 mov si,offset try_hint
1: lodsb
 test al,al
 jz 2f
 mov ah,0x0e
 xor bx,bx
 int 0x10
 jmp 1b
2:
 mov byte ptr [0x5418],0
 mov bp,[0x46c]
choice:
 mov ah,1
 int 0x16
 jz timeout
 xor ah,ah
 int 0x16
 cmp al,13
 je chosen
 or al,32
 mov ah,1
 cmp al,'t'
 je set_choice
 inc ah
 cmp al,'s'
 je set_choice
 inc ah
 cmp al,'d'
 je set_choice
 inc ah
 cmp al,'r'
 jne timeout
set_choice:
 mov byte ptr [0x5418],ah
 jmp chosen
timeout:
 mov ax,[0x46c]
 sub ax,bp
 cmp ax,73
 jb choice
chosen:
 mov si,offset loading_hint
1: lodsb
 test al,al
 jz 2f
 mov ah,0x0e
 xor bx,bx
 int 0x10
 jmp 1b
2:
#endif
 mov eax,0x80000000
 cpuid
 cmp eax,0x80000001
 jb cpu_fail
 mov eax,0x80000001
 cpuid
 bt edx,29
 jnc cpu_fail
 mov bx,[count]
 mov eax, PAYLOAD
 cmp bx,64
 je 1f
 shr eax,2
1: mov [lba],eax
 // Require contiguous usable RAM for stack, payload and heap.
 xor ebx,ebx
map:
 mov eax,0xe820
 mov edx,0x534d4150
 mov ecx,20
 mov di,0x5000
 int 0x15
 jc ram_fail
 cmp dword ptr [0x5010],1
 jne next
 cmp dword ptr [0x5004],0
 jne next
 mov eax,[0x5000]
 cmp eax,0xe00000
 ja next
 add eax,[0x5008]
 cmp eax,0x6000000
 jae ram
next:
 test ebx,ebx
 jnz map
 jmp ram_fail
ram:
 // Preserve the validated E820 entry while VBE reuses the query buffer.
 mov si,0x5000
 mov di,0x5400
 mov cx,10
 rep movsw
 in al,0x92
 and al,0xfe
 or al,2
 out 0x92,al
read:
 mov si,offset dap
 mov ax,[count]
 mov [dap+2],ax
 mov dl,[drive]
 mov ah,0x42
 int 0x13
 jc read_fail
 cli
 lgdt [gdtr]
 mov eax,cr0
 or eax,1
 mov cr0,eax
 .byte 0xea
 .word copy,8
copy:
 mov ax,16
 mov es,ax
 mov esi,0x10000
 mov edi,[dest]
 mov ecx,8192
 mov ds,ax
 .byte 0x67,0x66,0xf3,0xa5
 mov [dest],edi
 mov eax,cr0
 and al,0xfe
 mov cr0,eax
 .byte 0xea
 .word more,0
more:
 xor ax,ax
 mov ds,ax
 mov es,ax
 sti
 movzx eax,word ptr [count]
 add [lba],eax
 dec word ptr [remaining]
 jnz read
 // Find a packed BGRX linear VBE mode.
 mov ax,0x4f00
 mov di,0x5000
 int 0x10
 cmp ax,0x4f
 jne vbe_fail
 lfs si,[0x500e]
 mov bp,512
mode:
 dec bp
 jz vbe_fail
 mov cx,fs:[si]
 add si,2
 cmp cx,0xffff
 je vbe_fail
 mov di,0x5200
 mov ax,0x4f01
 push cx
 int 0x10
 pop bx
 cmp ax,0x4f
 jne mode
 mov al,[0x5200]
 and al,0x91
 cmp al,0x91
 jne mode
 cmp dword ptr [0x5212],0x03000400
 jne mode
 cmp byte ptr [0x5219],32
 jne mode
 cmp word ptr [0x5210],4096
 jne mode
 cmp byte ptr [0x5220],16
 jne mode
 or bx,0x4000
 mov ax,0x4f02
 int 0x10
 cmp ax,0x4f
 jne vbe_fail
 cli
 // Identity map 4 GiB using 2 MiB pages.
 xor eax,eax
 mov di,0x1000
 mov cx,4096
 rep stosd
 mov dword ptr [0x1000],0x2003
 mov di,0x2000
 mov eax,0x20003
 mov cx,4
1: stosd
 add di,4
 add eax,4096
 loop 1b
 mov ax,0x2000
 mov es,ax
 xor di,di
 mov eax,0x83
 mov cx,2048
2: stosd
 add di,4
 add eax,0x200000
 loop 2b
 lgdt [gdtr]
 mov eax,0x620
 mov cr4,eax
 mov eax,0x1000
 mov cr3,eax
 mov ecx,0xc0000080
 rdmsr
 or eax,0x100
 wrmsr
 mov eax,0x80000023
 mov cr0,eax
 .byte 0xea
 .word longmode,24
cpu_fail:
 mov si,offset cpu_msg
 jmp report_error
ram_fail:
 mov si,offset ram_msg
 jmp report_error
read_fail:
 mov si,offset read_msg
 jmp report_error
vbe_fail:
 mov si,offset vbe_msg
report_error:
 lodsb
 test al,al
 jz halted
 mov ah,0x0e
 xor bx,bx
 int 0x10
 jmp report_error
halted:
 cli
 hlt
 jmp halted
cpu_msg: .asciz "Boot stopped: x86-64 CPU required."
ram_msg: .asciz "Boot stopped: insufficient contiguous RAM."
read_msg: .asciz "Boot stopped: cannot read system image."
vbe_msg: .asciz "Boot stopped: no compatible 1024x768 VBE framebuffer."
.balign 8
gdt: .quad 0,0x008f9a000000ffff,0x00cf92000000ffff,0x00af9a000000ffff
gdtr: .word 31
 .long gdt
#if NATIVE
loading_hint: .asciz "Checking memory and reading the system image from boot media...\r\n"
try_hint: .asciz "YarixOS: Enter Normal | T Try | S Safe | D Diagnostics | R Read-only data\r\nT/S/D RAM only\r\n"
#endif
drive: .byte 0
count: .word 0
remaining: .word CHUNKS
dest: .long 0x1000000
.balign 4
dap: .byte 16,0
 .word 0,0,0x1000
lba: .quad 0
.code64
longmode:
 mov ax,16
 mov ds,ax
 mov es,ax
 mov ss,ax
 mov esp,0xffffe0
 // Legacy PIC IRQ0 and IRQ1, all other lines masked.
 mov al,0xfc
 out 0x21,al
 mov al,0xff
 out 0xa1,al
 mov eax,0x180000
 mov ax,offset timer
 mov [0x3080],eax
 mov ax,offset keyboard
 mov [0x3090],eax
 mov word ptr [0x3084],0x8e00
 mov word ptr [0x3094],0x8e00
 lidt [rip+idtr]
 mov ecx,[0x5228]
 mov eax,ENTRY
 call rax
timer:
 inc qword ptr [0x4000]
 jmp ack
keyboard:
 push rax
 in al,0x60
 mov [0x4008],al
 pop rax
ack:
 push rax
 mov al,0x20
 out 0x20,al
 pop rax
 iretq
idtr: .word 159
 .quad 0x3000
