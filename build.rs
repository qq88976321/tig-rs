// Build script: computes the compile-time configuration the upstream Makefile passes with -D
// and generates the built-in configuration from `tigrc`.
//
// * TIG_VERSION  — Makefile: `git describe` of the upstream checkout.  That repository is not
//   available here, so the value is the constant below unless the TIG_VERSION environment
//   variable is set at build time.
// * SYSCONFDIR   — Makefile: `sysconfdir ?= $(prefix)/etc` with `prefix ?= $(HOME)`, i.e. an
//   unconfigured `make` yields "$HOME/etc" (the reference C binary on this machine was built
//   with HOME=/root and contains "/root/etc/tigrc").  We do the same: $SYSCONFDIR if set at
//   build time, else "$HOME/etc", else "/etc".
// * TIG_USER_CONFIG — Makefile only passes it when set; default "~/.tigrc" (options.h).
// * builtin config — tools/make-builtin-config.sh: `sed 's/[[:space:]]*#.*//'`, collapse runs of
//   tabs into one tab, `read -r` (strips leading/trailing blanks), drop empty lines.
use std::env;
use std::fs;
use std::path::Path;

fn strip_comment(line: &[u8]) -> &[u8] {
    // sed 's/[[:space:]]*#.*//' : leftmost match = first '#', extended left over whitespace.
    match line.iter().position(|&c| c == b'#') {
        None => line,
        Some(hash) => {
            let mut start = hash;
            while start > 0 && is_space(line[start - 1]) {
                start -= 1;
            }
            &line[..start]
        }
    }
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn builtin_config(tigrc: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for raw in tigrc.split(|&c| c == b'\n') {
        let line = strip_comment(raw);
        // sed 's/\t\+/\t/g'
        let mut collapsed: Vec<u8> = Vec::with_capacity(line.len());
        for &c in line {
            if c == b'\t' && collapsed.last() == Some(&b'\t') {
                continue;
            }
            collapsed.push(c);
        }
        // `read -r line` strips leading and trailing IFS whitespace (space, tab).
        let mut s: &[u8] = &collapsed;
        while let [b' ' | b'\t', rest @ ..] = s {
            s = rest;
        }
        while let [rest @ .., b' ' | b'\t'] = s {
            s = rest;
        }
        if s.is_empty() {
            continue;
        }
        out.extend_from_slice(s);
        out.push(b'\n');
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=tigrc");
    println!("cargo:rerun-if-env-changed=TIG_VERSION");
    println!("cargo:rerun-if-env-changed=SYSCONFDIR");
    println!("cargo:rerun-if-env-changed=TIG_USER_CONFIG");
    println!("cargo:rerun-if-env-changed=HOME");

    let version = env::var("TIG_VERSION").unwrap_or_else(|_| "2.6.1-27-gfb7835f".to_string());
    println!("cargo:rustc-env=TIG_VERSION={}", version);

    let sysconfdir = env::var("SYSCONFDIR").unwrap_or_else(|_| match env::var("HOME") {
        Ok(home) if !home.is_empty() => format!("{}/etc", home),
        _ => "/etc".to_string(),
    });
    println!("cargo:rustc-env=TIG_SYSCONFDIR={}", sysconfdir);

    let user_config = env::var("TIG_USER_CONFIG").unwrap_or_else(|_| "~/.tigrc".to_string());
    println!("cargo:rustc-env=TIG_USER_CONFIG={}", user_config);

    let tigrc = fs::read("tigrc").expect("tigrc");
    let out_dir = env::var("OUT_DIR").unwrap();
    fs::write(Path::new(&out_dir).join("builtin-config"), builtin_config(&tigrc)).unwrap();

    // ncursesw is split into libncursesw + libtinfo on this platform.
    println!("cargo:rustc-link-lib=ncursesw");
    println!("cargo:rustc-link-lib=tinfo");
}
