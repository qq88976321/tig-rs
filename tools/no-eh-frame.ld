/* Linker script fragment for the tig binary (see build.rs): drop the unwind tables.
 * The INSERT makes lld keep its default layout and only apply the /DISCARD/. */
SECTIONS { /DISCARD/ : { *(.eh_frame) *(.eh_frame.*) } } INSERT AFTER .rodata;
