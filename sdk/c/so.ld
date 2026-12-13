PHDRS {
  image PT_LOAD FILEHDR PHDRS FLAGS(5);
  dynamic PT_DYNAMIC FLAGS(4);
}
SECTIONS {
  . = SIZEOF_HEADERS;
  .text : { *(.text .text.*) } :image
  .rodata : { *(.rodata .rodata.*) }
  .dynsym : { *(.dynsym) }
  .dynstr : { *(.dynstr) }
  .hash : { *(.hash) }
  .dynamic : { *(.dynamic) } :image :dynamic
  .data : { *(.data .data.* .got .got.*) }
  .bss : { *(.bss .bss.* COMMON) }
  .rela.dyn : { *(.rela.dyn) }
  ASSERT(SIZEOF(.data) + SIZEOF(.bss) + SIZEOF(.rela.dyn) == 0, "Native libraries require read-only, relocation-free code")
}
