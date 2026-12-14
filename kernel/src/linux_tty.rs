//! Initial Linux TCGETS settings. Line editors inspect ECHO before
//! switching to raw mode and use the saved erase, EOF and kill keys.
pub(crate) const fn initial_modes() -> [u8; 36] {
    let mut modes = [0; 36];
    modes[12] = 8; // ECHO
    // c_line at 16, followed by c_cc (Linux asm-generic and x86).
    modes[17] = 3;   // VINTR
    modes[18] = 28;  // VQUIT
    modes[19] = 127; // VERASE
    modes[20] = 21;  // VKILL
    modes[21] = 4;   // VEOF
    modes[23] = 1;   // VMIN
    modes[25] = 17;  // VSTART
    modes[26] = 19;  // VSTOP
    modes[27] = 26;  // VSUSP
    modes[31] = 23;  // VWERASE
    modes[32] = 22;  // VLNEXT
    modes
}
