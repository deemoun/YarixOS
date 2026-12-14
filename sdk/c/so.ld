PHDRS {
  image PT_LOAD FILEHDR PHDRS FLAGS(5);
  dynamic PT_DYNAMIC FLAGS(4);
  private PT_LOAD FLAGS(6);
}
SECTIONS {
  . = SIZEOF_HEADERS;
  .text : { *(.text .text.*) } :image
  .plt : { *(.plt .iplt) }
  .rodata : { *(.rodata .rodata.*) }
  .dynsym : { *(.dynsym) }
  .dynstr : { *(.dynstr) }
  .hash : { *(.hash) }
  .rela.dyn : { *(.rela.dyn) }
  .rela.plt : { *(.rela.plt) }
  .dynamic : { *(.dynamic) } :image :dynamic
  . = ALIGN(4096);
  .data : { *(.data .data.* .got .got.*) } :private
  .bss : { *(.bss .bss.* COMMON) }
  .unsupported : { *(.init_array* .fini_array* .tdata* .tbss*) }
  ASSERT(SIZEOF(.unsupported) == 0, "TLS and constructors are not supported")
}
