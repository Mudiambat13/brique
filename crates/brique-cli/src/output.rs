//! Printing, for both executables.

/// Like `print!` and friends, but a closed pipe (`brique help | head -1`) is
/// ignored instead of panicking.
macro_rules! out {
    ($($a:tt)*) => {{ let _ = write!(std::io::stdout(), $($a)*); }};
}
macro_rules! outln {
    ($($a:tt)*) => {{ let _ = writeln!(std::io::stdout(), $($a)*); }};
}
macro_rules! errln {
    ($($a:tt)*) => {{ let _ = writeln!(std::io::stderr(), $($a)*); }};
}
