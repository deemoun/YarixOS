//! sh: the vibeOS shell.
//!
//! ```text
//! sh                     interactive (prompt, line editor, history, Tab completion)
//! sh -c '<commands>' [name [args]]   runs the commands, exits with the status of the last
//!                                    one (`$0` = name, else `sh`; `$1`... = args)
//! sh <script> [args]                 runs a script file the same way (`$0` = script)
//! ```
//!
//! I/O is abstract: the shell reads and writes byte streams over the handles it was given
//! (startup handle 0 = input, 1 = output: a console object, a channel or a file), so the same
//! binary runs on the serial console, inside the GUI terminal, or under a program capturing
//! its output. Optional startup handles, found by type: the root resource (enables
//! `poweroff`, `kill` of any pid) and a `yarixos_rt::tty` control channel (a terminal: window
//! size, Ctrl-C).
//!
//! **Modes.** Interactive on channels with a control channel (the GUI terminal): colours,
//! window title, Ctrl-C through the control channel. Interactive on the serial console
//! ([`console`]): the shell becomes the console's terminal and runs a second shell in a
//! session, so Ctrl-C (byte 0x03) follows the same rule as in the GUI terminal. With
//! `TERM=dumb` in the environment, or without a control channel, output is plain text.
//! `-c` and scripts: no prompt, no line editor, no colours.
//!
//! **Language**: a small scripting language, parsed once into a tree ([`sh::syntax`]) and run
//! by [`exec`] and [`compound`]: lists, pipelines, `if`/`while`/`until`/`for`/`case`,
//! `{ }`, `((...))`, `[[ ]]`, functions, `$(...)`, `$((...))`, `${...}` forms, here-documents.
//! Expansion is [`sh::expand`] with one splitting rule: variables are never split nor
//! patterns, an unquoted `$(...)` is split at blanks. The reference is the **Shell**
//! paragraph of AGENTS.md; the bash constructs left out are refused with a message naming
//! them. Statuses: a program's exit code; `127` command not found, `126` cannot execute,
//! `130` Ctrl-C, `128+n` for a program killed (`n` = 9) or crashed (11), `2` syntax or usage;
//! builtins give 0, or 1 after an error. **Streams**: output, and an error stream for messages
//! that is the output itself unless a redirection (`2>f`, `2>&1`, `>&2`, `&>f`, `|&`), a pipe
//! or `$(...)` sets it apart ([`out`]): a program gets one (`Command::stderr`) only when its
//! errors must go elsewhere than its output.
//!
//! **Builtins** (`help` lists them): the language's ([`lang`]: `test`, `read`, `printf`,
//! `set`...), the file commands of [`files`], the shell commands of [`builtins`] and
//! [`shell`] (`ps`, `threads`, `mem`, `jobs`, `kill`, `poweroff`, `reboot`, `run`), the
//! small tools of [`tools`] (`sleep`, `seq`, `command -v`...). Anything else runs `/bin/<name>` (or a path) with the shell's
//! environment (working directory and exported variables, see `yarixos_rt::env`); a file the
//! kernel refuses as not a program runs as a script when it is one (`#!` line, or text:
//! [`sh::script`]), so `./hello.sh` works like `sh hello.sh`. In a
//! pipeline or in the background a builtin runs as `sh --builtin <name> <args>`, a process
//! of its own (so `cd` there changes nothing, as in a POSIX subshell).

#![cfg_attr(any(target_os = "none", yarix_freestanding), no_std)]
#![cfg_attr(any(target_os = "none", yarix_freestanding), no_main)]

#[cfg(any(target_os = "none", yarix_freestanding))]
extern crate alloc;

/// Formatted output to the shell's (or the running builtin's) output.
#[cfg(any(target_os = "none", yarix_freestanding))]
macro_rules! out {
    ($sh:expr, $($arg:tt)*) => {{
        let _ = core::fmt::Write::write_fmt(&mut $sh.out, format_args!($($arg)*));
        $sh.out_check();
    }};
}

/// A message (an error, a warning, a `set -x` trace) to the error stream of what runs in the
/// shell, which is its output unless redirected apart.
#[cfg(any(target_os = "none", yarix_freestanding))]
macro_rules! eout {
    ($sh:expr, $($arg:tt)*) => {{
        let _ = core::fmt::Write::write_fmt($sh.eout(), format_args!($($arg)*));
        $sh.out_check();
    }};
}

/// An error message from a builtin: printed like [`eout!`], and the builtin's status is 1.
#[cfg(any(target_os = "none", yarix_freestanding))]
macro_rules! err {
    ($sh:expr, $($arg:tt)*) => {{ $sh.failed = true; eout!($sh, $($arg)*) }};
}

#[cfg(any(target_os = "none", yarix_freestanding))]
mod builtins;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod identity;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod admin;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod compound;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod console;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod exec;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod files;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod input;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod lang;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod out;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod shell;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod term;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod tools;
#[cfg(any(target_os = "none", yarix_freestanding))]
mod vars;

#[cfg(any(target_os = "none", yarix_freestanding))]
use shell::Shell;

#[cfg(any(target_os = "none", yarix_freestanding))]
yarixos_rt::entry!(shell::main);

#[cfg(any(target_os = "none", yarix_freestanding))]
const DEFAULT_USER: &str = "yarix";

/// Host builds (`cargo test -p sh`) only exercise the library.
#[cfg(not(any(target_os = "none", yarix_freestanding)))]
fn main() {}
