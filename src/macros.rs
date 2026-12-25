// Copyright (c) 2006-2026 Jonas Fonseca <jonas.fonseca@gmail.com>
// Modified: ported from C to Rust for tig-rs by qq88976321, 2026-12-25.
//
// This program is free software; you can redistribute it and/or
// modify it under the terms of the GNU General Public License as
// published by the Free Software Foundation; either version 2 of
// the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! printf-like macros.
//!
//! **Convention:** every variadic C function `f(fmt, ...)` exists in Rust as
//!
//! * a function `f(msg: &[u8])` (same module as in C) taking the *already formatted* text, and
//! * a macro `f!(fmt, args...)` defined here that formats with [`bformat!`] (C format string
//!   syntax, byte arguments) and calls the function.
//!
//! The macros are `#[macro_export]`ed and this module is declared first with `#[macro_use]`,
//! so they are usable unqualified everywhere in the crate.

/// C `error(fmt, ...)`: remember the message, evaluate to `ERROR_CUSTOM_MESSAGE`.
#[macro_export]
macro_rules! error {
    ($fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::util::error_format(::core::convert::AsRef::<[u8]>::as_ref($fmt), &[$($crate::string::BArg::barg(&$arg)),*])
    };
}

/// C `success(fmt, ...)`: remember the message, evaluate to `SUCCESS`.
#[macro_export]
macro_rules! success {
    ($($arg:tt)*) => { $crate::util::success(&$crate::bformat!($($arg)*)) };
}

/// C `die(fmt, ...)`: restore the terminal, print `tig-rs: <msg>` and exit(1).  Type `!`.
#[macro_export]
macro_rules! die {
    ($fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::util::die_format(::core::convert::AsRef::<[u8]>::as_ref($fmt), &[$($crate::string::BArg::barg(&$arg)),*])
    };
}

/// C `warn(fmt, ...)`: print `tig-rs warning: <msg>` to stderr.
#[macro_export]
macro_rules! warn {
    ($fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::util::warn_format(::core::convert::AsRef::<[u8]>::as_ref($fmt), &[$($crate::string::BArg::barg(&$arg)),*])
    };
}

/// C `report(fmt, ...)`: show a message in the status line.
#[macro_export]
macro_rules! report {
    ($fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::display::report_format(::core::convert::AsRef::<[u8]>::as_ref($fmt), &[$($crate::string::BArg::barg(&$arg)),*])
    };
}

/// C `update_status(fmt, ...)`.
#[macro_export]
macro_rules! update_status {
    ($($arg:tt)*) => { $crate::display::update_status(&$crate::bformat!($($arg)*)) };
}

/// C `update_status_with_context(context, fmt, ...)`; `context` is `Option<&[u8]>`.
#[macro_export]
macro_rules! update_status_with_context {
    ($context:expr, $($arg:tt)*) => {
        $crate::display::update_status_with_context($context, &$crate::bformat!($($arg)*))
    };
}

/// C `io_open(io, fmt, ...)`: open the formatted file name ("" = dup stdin) for reading.
#[macro_export]
macro_rules! io_open {
    ($io:expr, $($arg:tt)*) => { $crate::io::io_open($io, &$crate::bformat!($($arg)*)) };
}

/// C `io_printf(io, fmt, ...)`.
#[macro_export]
macro_rules! io_printf {
    ($io:expr, $($arg:tt)*) => { $crate::io::io_printf($io, &$crate::bformat!($($arg)*)) };
}

/// C `io_fprintf(file, fmt, ...)`; `file` is a `&mut dyn std::io::Write`-compatible place.
#[macro_export]
macro_rules! io_fprintf {
    ($file:expr, $($arg:tt)*) => { $crate::io::io_fprintf($file, &$crate::bformat!($($arg)*)) };
}

/// C `io_trace(fmt, ...)`: append to `$TIG_TRACE`.
#[macro_export]
macro_rules! io_trace {
    ($($arg:tt)*) => { $crate::io::io_trace(&$crate::bformat!($($arg)*)) };
}

/// C `draw_formatted(view, type, fmt, ...)`.
#[macro_export]
macro_rules! draw_formatted {
    ($view:expr, $type:expr, $($arg:tt)*) => {
        $crate::draw::draw_formatted($view, $type, &$crate::bformat!($($arg)*))
    };
}

/// C `add_line_format(view, type, fmt, ...)` -> `Option<usize>` (line index).
#[macro_export]
macro_rules! add_line_format {
    ($view:expr, $type:expr, $($arg:tt)*) => {
        $crate::view::add_line_format($view, $type, &$crate::bformat!($($arg)*))
    };
}

/// C `append_line_format(view, line, fmt, ...)`.
#[macro_export]
macro_rules! append_line_format {
    ($view:expr, $line:expr, $($arg:tt)*) => {
        $crate::view::append_line_format($view, $line, &$crate::bformat!($($arg)*))
    };
}

/// `argv!["git", "log", encoding_arg(), &some_bstring, ...]` builds a `[&[u8]; N]` argument
/// array: the Rust spelling of `const char *argv[] = { ..., NULL }` (no NULL terminator).
/// Elements are anything implementing [`crate::argv::IntoArg`]: `&str`, `&[u8]`, `&BString`,
/// `&Rev`, `&[u8; N]`, `&String` (pass owned values by reference).
/// Pass the array as `&argv![...]` (or `&argv` if bound to a variable) to functions taking
/// `&[S] where S: AsRef<[u8]>`.
#[macro_export]
macro_rules! argv {
    ($($arg:expr),* $(,)?) => {
        [$($crate::argv::IntoArg::into_arg($arg)),*]
    };
}

/// Defines a C-style bit flag type (`enum view_flag` and friends): a `Copy` newtype over an
/// integer with one associated constant per flag (`ViewFlag::LOG_LIKE`) plus a module-level
/// constant with the C name (`VIEW_LOG_LIKE`).  Supports `|`, `&`, `!`, `|=`, `&=`.
///
/// * `a.has(b)` is C `a & b` used as a truth value (any common bit),
/// * `a.contains(b)` is `(a & b) == b`,
/// * `a.union(b)` is a `const fn` `|` for use in statics.
macro_rules! c_flags {
    ($(#[$meta:meta])* pub struct $name:ident($ty:ty) {
        $( $(#[$fmeta:meta])* $flag:ident, $cname:ident = $value:expr; )*
    }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
        pub struct $name(pub $ty);

        impl $name {
            $( $(#[$fmeta])* pub const $flag: $name = $name($value); )*

            #[inline]
            pub const fn bits(self) -> $ty {
                self.0
            }
            #[inline]
            pub const fn from_bits(bits: $ty) -> $name {
                $name(bits)
            }
            #[inline]
            pub const fn union(self, other: $name) -> $name {
                $name(self.0 | other.0)
            }
            /// C `flags & other` as a condition: any bit in common.
            #[inline]
            pub const fn has(self, other: $name) -> bool {
                self.0 & other.0 != 0
            }
            /// All bits of `other` are set.
            #[inline]
            pub const fn contains(self, other: $name) -> bool {
                self.0 & other.0 == other.0
            }
            #[inline]
            pub const fn is_empty(self) -> bool {
                self.0 == 0
            }
        }

        $( $(#[$fmeta])* pub const $cname: $name = $name::$flag; )*

        impl std::ops::BitOr for $name {
            type Output = $name;
            #[inline]
            fn bitor(self, rhs: $name) -> $name {
                $name(self.0 | rhs.0)
            }
        }
        impl std::ops::BitOrAssign for $name {
            #[inline]
            fn bitor_assign(&mut self, rhs: $name) {
                self.0 |= rhs.0;
            }
        }
        impl std::ops::BitAnd for $name {
            type Output = $name;
            #[inline]
            fn bitand(self, rhs: $name) -> $name {
                $name(self.0 & rhs.0)
            }
        }
        impl std::ops::BitAndAssign for $name {
            #[inline]
            fn bitand_assign(&mut self, rhs: $name) {
                self.0 &= rhs.0;
            }
        }
        impl std::ops::Not for $name {
            type Output = $name;
            #[inline]
            fn not(self) -> $name {
                $name(!self.0)
            }
        }
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, concat!(stringify!($name), "({:#x})"), self.0)
            }
        }
    };
}
