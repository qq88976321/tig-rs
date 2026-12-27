//! Differential test of the `base` modules (string, utf8data, util, types, request, map,
//! parse) against the upstream C implementation.
//!
//! `tests/c_base_diff.txt` is the output of `tools/base-diff/cdriver.c`, a C program linked
//! against the upstream object files; this test mirrors that driver statement by statement
//! and must produce the same bytes.  Most sections print one hash per block of test cases;
//! run both with `DIFF_VERBOSE=1` to get one line per case when hunting a difference:
//!
//! ```sh
//! DIFF_VERBOSE=1 ./cdriver $TIG/test > /tmp/c.txt
//! DIFF_VERBOSE=1 BASE_DIFF_OUT=/tmp/rust.txt cargo test --test base_c_diff; diff /tmp/c.txt /tmp/rust.txt
//! ```
//!
//! Everything runs in ONE test function: the modules use global state (static result
//! buffers, caches, `TZ`), which must not be touched from several test threads.

use tig::map::*;
use tig::parse::*;
use tig::request::*;
use tig::string::*;
use tig::tig::SIZEOF_STR;
use tig::types::*;
use tig::util::*;
use tig::{bformat, bwrite, error, success};

/*
 * Deterministic random numbers and hashing.
 */

struct Driver {
    out: Vec<u8>,
    verbose: bool,
    rng_state: u64,
    fnv: u64,
    block_hash: u64,
}

impl Driver {
    fn rnd(&mut self) -> u64 {
        let mut x = self.rng_state;

        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        x.wrapping_mul(2685821657736338717)
    }

    fn rnd_n(&mut self, n: u32) -> u32 {
        ((self.rnd() >> 33) % n as u64) as u32
    }

    fn h_reset(&mut self) {
        self.fnv = 1469598103934665603;
    }

    fn h_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.fnv ^= byte as u64;
            self.fnv = self.fnv.wrapping_mul(1099511628211);
        }
    }

    fn h_int(&mut self, value: i64) {
        self.h_bytes(&value.to_le_bytes());
    }

    fn h_str(&mut self, str: &[u8]) {
        self.h_bytes(cstr(str));
        self.h_int(-1);
    }

    /// Print the hash of a block of test cases; in verbose mode every case is printed.
    fn h_case(&mut self, section: &str, index: i64, block: i64) {
        if self.verbose {
            bwrite!(self.out, "%s %ld %016llx\n", section, index, self.fnv);
            return;
        }
        self.block_hash = self.block_hash.wrapping_mul(1099511628211).wrapping_add(self.fnv);
        if (index + 1) % block == 0 {
            bwrite!(self.out, "%s %ld %016llx\n", section, index, self.block_hash);
            self.block_hash = 0;
        }
    }

    /*
     * Test strings.
     */

    fn gen_cp(&mut self) -> u32 {
        let range = RANGES[self.rnd_n(RANGES.len() as u32) as usize];

        range.0 + self.rnd_n(range.1 - range.0 + 1)
    }

    /// A test string without embedded NULs.
    fn gen_string(&mut self) -> Vec<u8> {
        let kind = self.rnd_n(8);
        let len = self.rnd_n(40);
        let mut buf = Vec::new();

        for _ in 0..len {
            match kind {
                0 => {
                    let c = 0x20 + self.rnd_n(0x5f);
                    buf.push(c as u8);
                }
                1 => {
                    let r = self.rnd_n(10);
                    if r == 0 {
                        buf.push(b'\t');
                    } else if r == 1 {
                        let c = 1 + self.rnd_n(31);
                        buf.push(c as u8);
                    } else if r == 2 {
                        buf.push(0x7f);
                    } else {
                        let c = 0x20 + self.rnd_n(0x5f);
                        buf.push(c as u8);
                    }
                }
                2 => {
                    let c = 1 + self.rnd_n(255);
                    buf.push(c as u8);
                }
                3 => {
                    let cp = self.gen_cp();
                    enc(cp, &mut buf);
                }
                4 => {
                    let r = self.rnd_n(8);
                    if r < 2 {
                        let cp = self.gen_cp();
                        enc(cp, &mut buf);
                    } else if r == 2 {
                        buf.push(b'\t');
                    } else {
                        let c = 0x20 + self.rnd_n(0x5f);
                        buf.push(c as u8);
                    }
                }
                5 => {
                    let cp = self.gen_cp();
                    let start = buf.len();
                    let mut c = enc(cp, &mut buf);
                    if c > 1 && self.rnd_n(3) == 0 {
                        c -= 1;
                    }
                    buf.truncate(start + c);
                    if self.rnd_n(8) == 0 {
                        let c = 0x80 + self.rnd_n(0x80);
                        buf.push(c as u8);
                    }
                }
                6 => {
                    let r = self.rnd_n(12);
                    if r == 0 {
                        let cp = self.gen_cp();
                        enc(cp, &mut buf);
                    } else if r == 1 {
                        let c = b'A' as u32 + self.rnd_n(26);
                        buf.push(c as u8);
                    } else {
                        let c = b'a' as u32 + self.rnd_n(26);
                        buf.push(c as u8);
                    }
                }
                _ => {
                    let r = self.rnd_n(8);
                    if r == 0 {
                        let c = b" .-@_,'\t"[self.rnd_n(8) as usize];
                        buf.push(c);
                    } else if r == 1 {
                        let cp = self.gen_cp();
                        enc(cp, &mut buf);
                    } else {
                        let mut c = b'a' as u32 + self.rnd_n(26);
                        if self.rnd_n(5) == 0 {
                            c -= 32;
                        }
                        buf.push(c as u8);
                    }
                }
            }
        }

        buf
    }
}

fn enc(cp: u32, buf: &mut Vec<u8>) -> usize {
    if cp < 0x80 {
        buf.push(cp as u8);
        1
    } else if cp < 0x800 {
        buf.push(0xc0 | (cp >> 6) as u8);
        buf.push(0x80 | (cp & 0x3f) as u8);
        2
    } else if cp < 0x10000 {
        buf.push(0xe0 | (cp >> 12) as u8);
        buf.push(0x80 | ((cp >> 6) & 0x3f) as u8);
        buf.push(0x80 | (cp & 0x3f) as u8);
        3
    } else {
        buf.push(0xf0 | (cp >> 18) as u8);
        buf.push(0x80 | ((cp >> 12) & 0x3f) as u8);
        buf.push(0x80 | ((cp >> 6) & 0x3f) as u8);
        buf.push(0x80 | (cp & 0x3f) as u8);
        4
    }
}

static RANGES: [(u32, u32); 27] = [
    (0x80, 0x24f),
    (0x300, 0x36f),
    (0x370, 0x52f),
    (0x590, 0x6ff),
    (0x900, 0xdff),
    (0x1100, 0x11ff),
    (0x1e00, 0x1fff),
    (0x2000, 0x206f),
    (0x20d0, 0x20ff),
    (0x2100, 0x27bf),
    (0x2e80, 0x30ff),
    (0x4e00, 0x4eff),
    (0xac00, 0xacff),
    (0xd7b0, 0xd7ff),
    (0xd800, 0xdfff),
    (0xfe00, 0xfe0f),
    (0xfe30, 0xfe6f),
    (0xff00, 0xffef),
    (0x1f1e6, 0x1f1ff),
    (0x1f300, 0x1f64f),
    (0x1f900, 0x1faff),
    (0x1f3fb, 0x1f3ff),
    (0xe0000, 0xe01ef),
    (0x1, 0x10ffff),
    (0x10400, 0x1044f),
    (0x1e900, 0x1e943),
    (0x200b, 0x200f),
];

fn sign(value: i32) -> i32 {
    value.signum()
}

/*
 * string.c
 */

fn hash_utf8_string(d: &mut Driver, s: &[u8]) {
    let len = s.len();
    let mut dst = BString::new();

    d.h_int(utf8_width(s) as i64);
    d.h_int(utf8_string_contains_uppercase(s) as i64);
    d.h_int(utf8_char_length(s) as i64);
    d.h_int(utf8_to_unicode(s) as i64);
    d.h_int(utf8_to_unicode(&s[..len.min(2)]) as i64);
    d.h_int(unicode_width(utf8_to_unicode(s), 8) as i64);

    for skip in [0usize, 1, 2, 5] {
        for max_width in [0usize, 1, 2, 3, 7, 20] {
            for reserve in [false, true] {
                for tab_size in [1, 3, 8] {
                    let mut start = 0;
                    let mut width = 0;
                    let mut trimmed = 0;
                    let ret = utf8_length(s, &mut start, skip, &mut width, max_width, &mut trimmed, reserve, tab_size);

                    d.h_int(ret as i64);
                    d.h_int(start as i64);
                    d.h_int(width as i64);
                    d.h_int(trimmed as i64);
                }
            }
        }
    }

    d.h_int(utf8_width_of(&s[..len / 2], -1) as i64);
    d.h_int(utf8_width_of(&s[..len / 2], 3) as i64);
    d.h_int(utf8_width_max(s, 5) as i64);

    let pos = string_expand(&mut dst, 64, s, 8);
    d.h_int(pos as i64);
    d.h_str(&dst);
    let pos = string_expand(&mut dst, 16, s, 3);
    d.h_int(pos as i64);
    d.h_str(&dst);
    let pos = string_expand(&mut dst, 256, &s[..len / 2], 1);
    d.h_int(pos as i64);
    d.h_str(&dst);
}

fn test_codepoints(d: &mut Driver) {
    d.h_reset();
    for cp in 0..0x110000u32 {
        let mut buf = Vec::new();

        enc(cp, &mut buf);
        d.h_int(tig::utf8data::charwidth(cp) as i64);
        d.h_int(tig::utf8data::is_uppercase(cp) as i64);
        d.h_int(unicode_width(cp as u64, 8) as i64);
        d.h_int(utf8_to_unicode(&buf) as i64);
        d.h_int(utf8_char_length(&buf) as i64);
        /* The C strings end at a NUL byte (U+0000). */
        d.h_int(utf8_width(cstr(&buf)) as i64);
        d.h_int(utf8_string_contains_uppercase(&buf) as i64);
        if (cp & 0xfff) == 0xfff {
            bwrite!(d.out, "cps %06x %016llx\n", cp, d.fnv);
            d.h_reset();
        }
    }
    bwrite!(
        d.out,
        "width-invalid %d %d %d %d\n",
        unicode_width(0x110000, 8),
        unicode_width(0xffffffff, 8),
        unicode_width(0x100000041, 8),
        unicode_width(0x80000000, 8)
    );
}

fn test_utf8_random(d: &mut Driver) {
    for i in 0..20000 {
        let buf = d.gen_string();

        d.h_reset();
        hash_utf8_string(d, &buf);
        d.h_case("utf8", i, 100);
    }
}

fn test_utf8_file(d: &mut Driver, name: &str) {
    /* The reference hashes were made from the upstream files: a test file whose
     * expectations have changed since is read from its pristine copy. */
    let mut path = format!("{}/tests/fixtures/corpus/{}", env!("CARGO_MANIFEST_DIR"), name);
    if !std::path::Path::new(&path).exists() {
        path = format!("{}/test/{}", env!("CARGO_MANIFEST_DIR"), name);
    }
    let data = std::fs::read(&path).unwrap_or_else(|err| panic!("Failed to open {path}: {err}"));
    let mut lines = 0;

    d.h_reset();
    let mut rest = &data[..];
    while !rest.is_empty() {
        let (line, next) = match rest.iter().position(|&c| c == b'\n') {
            Some(pos) => (&rest[..pos], &rest[pos + 1..]),
            None => (rest, &rest[rest.len()..]),
        };
        rest = next;
        if line.contains(&0) {
            continue;
        }
        hash_utf8_string(d, line);
        lines += 1;
        if d.verbose {
            bwrite!(d.out, "file %s %ld %016llx\n", name, lines, d.fnv);
        }
    }
    bwrite!(d.out, "file %s %ld %016llx\n", name, lines, d.fnv);
}

fn test_string(d: &mut Driver) {
    let revs: [&[u8]; 7] = [
        b"",
        b"abc def",
        b"0123456789012345678901234567890123456789abc def",
        b"0123456789012345678901234567890123456789",
        b"  x",
        b"a\tb",
        b"1234567",
    ];
    let commit_lines: [&[u8]; 5] = [
        b"commit 0123456789012345678901234567890123456789",
        b"commit -1234 5678",
        b"commit <<<abcdef0 rest",
        b"commit ",
        b"commit ---",
    ];
    let numbers: [&[u8]; 12] = [
        b"",
        b"0",
        b"12345",
        b"12a45",
        b" 1",
        b"0123456",
        b"012345",
        b"abcdef0",
        b"ABCDEF0123",
        b"0123456789abcdef0123456789abcdef01234567",
        b"0123456789abcdef0123456789abcdef012345678",
        b"g123456",
    ];
    let trims: [&[u8]; 10] = [b"", b" ", b"  ", b"a", b" a", b"a ", b"  a b \n", b"\t\n", b"x \t\r\n ", b" \x0b\x0cy"];

    for (i, rev) in revs.iter().enumerate() {
        let mut dst = b"unchanged".to_vec();
        string_copy_rev(&mut dst, rev);
        bwrite!(d.out, "rev %zu [%s]\n", i, dst);

        /* The same into a Rev. */
        let mut id = Rev::from_bytes(b"unchanged");
        string_copy_rev(&mut id, rev);
        assert_eq!(id.as_bytes(), &dst[..]);
    }
    for (i, line) in commit_lines.iter().enumerate() {
        let mut dst = b"unchanged".to_vec();
        string_copy_rev_from_commit_line(&mut dst, line);
        bwrite!(d.out, "commit-line %zu [%s]\n", i, dst);
    }
    for (i, number) in numbers.iter().enumerate() {
        bwrite!(d.out, "number %zu %d %d\n", i, string_isnumber(number), iscommit(number));
    }
    for (i, trim) in trims.iter().enumerate() {
        bwrite!(d.out, "trim %zu [%s]", i, string_trim(trim));
        bwrite!(d.out, " [%s]\n", string_trim_end(trim));
    }

    bwrite!(
        d.out,
        "suffixcmp %d %d %d %d %d %d\n",
        sign(suffixcmp(b"diff-highlight.perl", -1, b".perl")),
        sign(suffixcmp(b"refs/tags/v1^{}", 15, b"^{}")),
        sign(suffixcmp(b"^{}", 3, b"^{}")),
        sign(suffixcmp(b"abc", -1, b"")),
        sign(suffixcmp(b"abcdef", 3, b"bc")),
        sign(suffixcmp(b"abcdef", 3, b"ef"))
    );

    let mut dst = BString::new();
    let mut pos = 0;
    bwrite!(d.out, "nformat %d", tig::string_format_from!(dst, 8, &mut pos, "%s", "abc"));
    bwrite!(d.out, " %d", tig::string_format_from!(dst, 8, &mut pos, "%d", 0));
    bwrite!(d.out, " %d", tig::string_format_from!(dst, 8, &mut pos, "%s", "defgh"));
    bwrite!(d.out, " [%s] %zu", dst, pos);
    bwrite!(d.out, " %d", tig::string_format_from!(dst, 8, &mut pos, "%s", ""));
    bwrite!(d.out, " [%s] %zu\n", dst, pos);

    for n in 0..20000 {
        let mut buf1 = d.gen_string();
        let mut buf2 = d.gen_string();
        let mut len1 = buf1.len();
        let mut len2 = buf2.len();

        /* Make related version-like strings most of the time. */
        if n % 4 != 0 {
            let a = d.rnd_n(30);
            let b = d.rnd_n(30);
            let c = d.rnd_n(3);
            let e = d.rnd_n(3);

            buf1 = bformat!("v%u.%u%s", d.rnd_n(3), a, if c == 0 { "" } else if c == 1 { "-rc1" } else { ".0" });
            len1 = buf1.len();
            buf2 = bformat!("v%u.%u%s", d.rnd_n(3), b, if e == 0 { "" } else if e == 1 { "-rc2" } else { ".10" });
            len2 = buf2.len();
        }
        d.h_reset();
        d.h_int(strcmp_numeric(&buf1, &buf2) as i64);
        d.h_int(strcmp_numeric(&buf2, &buf1) as i64);
        d.h_int(strcmp_numeric(&buf1, &buf1) as i64);
        d.h_int((len1 + len2) as i64);
        d.h_case("strcmp_numeric", n, 500);
    }
}

/*
 * types.c, request.c
 */

fn test_types(d: &mut Driver) {
    let enums = [
        "author",
        "commit_order",
        "date",
        "file_size",
        "filename",
        "graphic",
        "graph_display",
        "ignore_case",
        "ignore_space",
        "vertical_split",
        "view_column_type",
        "reference_type",
        "refresh_mode",
        "status_label",
    ];
    let names = [
        "no",
        "NO",
        "relative-compact",
        "RELATIVE_COMPACT",
        "Relative_compact",
        "relative compact",
        "relative-compac",
        "relative-compactx",
        "",
        "full",
        "email-user",
        "utf-8",
        "UTF_8",
        "default",
        "auto",
        "units",
        "always",
        "some",
        "at-eol",
        "commit_title",
        "line-number",
    ];
    let mut buf = BString::new();

    d.h_reset();
    foreach_request(&mut |req_info, group| {
        let mut name = BString::new();

        enum_name_copy(&mut name, SIZEOF_STR, req_info.name.as_bytes());
        d.h_int(get_request(req_info.name.as_bytes()).0 as i64);
        d.h_int(get_request(&name).0 as i64);
        d.h_str(&get_request_name(req_info.request));
        for (i, c) in name.iter_mut().enumerate() {
            if i % 3 == 0 {
                *c = ascii_toupper(*c as i32) as u8;
            }
        }
        d.h_int(get_request(&name).0 as i64);
        name.push(b'x');
        d.h_int(get_request(&name).0 as i64);
        d.h_str(group.as_bytes());
        true
    });
    bwrite!(d.out, "requests %016llx\n", d.fnv);
    bwrite!(
        d.out,
        "request-names %d %d %d %d [%s] [%s] [%s]\n",
        get_request(b"").0,
        get_request(b"quit").0,
        get_request(b"view-main").0,
        get_request(b"nonexistent").0,
        get_request_name(REQ_UNKNOWN),
        get_request_name(Request(REQ_RUN_REQUESTS.0 + 3)),
        get_request_name(REQ_NONE)
    );

    for name in enums {
        let map = find_enum_map(name.as_bytes()).unwrap();

        bwrite!(d.out, "enum %s", name);
        for (j, name) in names.iter().enumerate() {
            let mut value = -1;

            if map_enum_do(map.entries, &mut value, name.as_bytes()) {
                bwrite!(d.out, " %zu=%d", j, value);
            }
        }
        for entry in map.entries {
            bwrite!(d.out, " %s", enum_name(entry.name));
        }
        bwrite!(d.out, "\n");
    }
    bwrite!(d.out, "enum-missing %d\n", find_enum_map(b"nonexistent").is_none());

    bwrite!(d.out, "enum_name [%s]", enum_name("FOO_Bar-baz"));
    bwrite!(d.out, " [%s]", enum_name(""));
    bwrite!(d.out, " %d", enum_name_copy(&mut buf, 5, b"LONG_NAME"));
    bwrite!(d.out, " [%s]", buf);
    bwrite!(d.out, " %d", enum_name_prefixed(&mut buf, SIZEOF_STR, b"main", b"DATE_Display"));
    bwrite!(d.out, " [%s]", buf);
    bwrite!(d.out, " %d", enum_name_prefixed(&mut buf, SIZEOF_STR, b"", b"Line_Number"));
    bwrite!(d.out, " [%s]\n", buf);
    bwrite!(
        d.out,
        "enum_compare %d %d %d %d %d %d\n",
        sign(string_enum_compare(b"Diff-Header", b"DIFF_HEADER", 11)),
        sign(string_enum_compare(b"abc", b"abd", 3)),
        sign(string_enum_compare(b"abc", b"abd", 2)),
        sign(string_enum_compare(b"a-c", b"a_c", 3)),
        sign(string_enum_compare(b"a-c", b"abc", 3)),
        sign(string_enum_compare(b"b", b"a", 1))
    );
}

/*
 * map.c
 */

#[derive(Default)]
struct Entry {
    key: BString,
    value: i32,
}

fn map_hash(d: &mut Driver, map: &mut StringMap<Option<Box<Entry>>>) -> i64 {
    let mut count = 0;

    d.h_reset();
    string_map_foreach(map, &mut |entry| {
        let entry = entry.as_ref().unwrap();

        d.h_str(&entry.key);
        d.h_int(entry.value as i64);
        count += 1;
        true
    });
    count
}

fn test_map(d: &mut Driver) {
    let mut ops_map: StringMap<Option<Box<Entry>>> = StringMap::new(32);
    let mut name_map: StringMap<Option<Box<Entry>>> = StringMap::new(16);

    for i in 0..40000i64 {
        let r = d.rnd_n(10);
        let id = d.rnd_n(1 + (i / 4) as u32);
        let key = bformat!("%s%x", if !id.is_multiple_of(3) { "refs/heads/topic-" } else { "" }, id.wrapping_mul(2654435761));

        if r < 6 {
            let slot = string_map_put_to(&mut ops_map, &key).unwrap();
            match slot {
                None => *slot = Some(Box::new(Entry { key: key.clone(), value: 0 })),
                Some(entry) => entry.value += 1,
            }
        } else if r < 8 {
            let entry = string_map_remove(&mut ops_map, &key);
            d.h_reset();
            d.h_int(entry.map_or(-1, |entry| entry.unwrap().value as i64));
            d.h_case("map-remove", i, 1000000);
        } else if r == 8 {
            let entry = string_map_get(&mut ops_map, &key).map_or(-1, |entry| entry.as_ref().unwrap().value as i64);
            let slot = string_map_get_at(&mut ops_map, &key).map_or(-1, |entry| entry.as_ref().unwrap().value as i64);
            d.h_reset();
            d.h_int(entry);
            d.h_int(slot);
            d.h_case("map-get", i, 1000000);
        } else if d.rnd_n(2500) == 0 {
            string_map_clear(&mut ops_map);
        }

        if i % 250 == 249 {
            let count = map_hash(d, &mut ops_map);
            assert_eq!(count as usize, ops_map.len());
            bwrite!(d.out, "map %ld %ld %016llx\n", i, count, d.fnv);
        }
    }

    /* Insert only, like refs_by_name. */
    for i in 0..5000i64 {
        let kind = d.rnd_n(4);
        let key = if kind == 0 {
            /* C evaluates the arguments right to left here (x86-64 gcc). */
            let c = d.rnd_n(20);
            let b = d.rnd_n(40);
            let a = d.rnd_n(4);
            bformat!("v%u.%u.%u", a, b, c)
        } else if kind == 1 {
            bformat!("origin/topic-%u", d.rnd_n(3000))
        } else if kind == 2 {
            bformat!("feature/%x", d.rnd() as u32)
        } else {
            bformat!("branch-%u", i as u32)
        };
        let entry = Box::new(Entry { key: key.clone(), value: i as i32 });
        string_map_put(&mut name_map, &key, Some(entry));

        if i < 100 || i % 100 == 99 {
            let count = map_hash(d, &mut name_map);
            bwrite!(d.out, "names %ld %ld %016llx\n", i, count, d.fnv);
        }
    }
    let mut count = 0;
    bwrite!(d.out, "names-first");
    string_map_foreach(&mut name_map, &mut |entry| {
        bwrite!(d.out, " %s", entry.as_ref().unwrap().key);
        count += 1;
        count < 12
    });
    bwrite!(d.out, "\n");
    bwrite!(
        d.out,
        "map-hash %u %u %u\n",
        string_map_hash_helper(b""),
        string_map_hash_helper(b"refs/heads/master"),
        string_map_hash_helper(b"\xff\xfe high bytes")
    );
}

/*
 * parse.c
 */

macro_rules! id {
    () => {
        "0123456789abcdef0123456789abcdef01234567"
    };
}

fn test_parse(d: &mut Driver) {
    let chunks: [&str; 25] = [
        "@@ -1,2 +3,4 @@",
        "@@ -1 +1 @@ foo",
        "@@@ -1,2 -3,4 +5,6 @@@",
        "@@ -0,0 +1,10 @@",
        "@@ -12,5 +14 @@ ctx",
        "@@ - +1 @@",
        "@@ -5,x +1 @@",
        "@@ -18446744073709551616,1 +2 @@",
        "@@ -1,2+3,4 @@",
        "@@@@ -1 -1 -1 +1 @@@@",
        "foo",
        "@@",
        "@@ -1  ,2 +3 @@",
        "@@ -1,2 +3,4",
        "@@ -1,2",
        "@@ -1,2 3,4 @@",
        "@@ -1,-2 +3 @@",
        "@@ - 7,2 + 8,3 @@",
        "@@@ -1,2 -3,4 +5,6",
        "",
        "@@ -4294967296,4294967297 +8589934592,1 @@",
        "@@@ -10 -20,0 +30,5 @@@ int main()",
        "@@ -1,2 +3,",
        "@@ -1,2 +",
        "@@ -+5 +6 @@",
    ];
    let blames: [&str; 15] = [
        concat!(id!(), " 12 34 5"),
        concat!(id!(), " 12 34"),
        concat!(id!(), " 12"),
        concat!(id!(), "x12 34"),
        id!(),
        "0123 1 2 3",
        concat!(id!(), "  12 34"),
        concat!(id!(), " 1 2 x"),
        concat!(id!(), " 007 08 09 trailing"),
        concat!(id!(), " 1 x 3"),
        concat!(id!(), " 4294967295 2147483647 1"),
        concat!(id!(), " 1"),
        concat!(id!(), " 12 34 "),
        "",
        concat!(id!(), "89 12 34 5"),
    ];
    let authors: [&str; 25] = [
        "Jonas Fonseca <fonseca@diku.dk> 1138474660 +0100",
        " <email@address.tld> 1138474660 +0100",
        "Name <> 123 -0730",
        "<> 1 +0000",
        "",
        "   ",
        "Name Only",
        "Name <email",
        "Name email> 5 +0100",
        "A > B < C 77 +0200",
        "N <e> 1138474660",
        "N <e> 1138474660 +01000",
        "N <e>1138474660 +0100",
        "  Spaces  Name   <  sp@ce  >   99 +0900",
        "N <e> -5 -0800",
        "N <e> abc +0100",
        "Jonas Fonseca <fonseca@diku.dk> 1138474660 +0100",
        "ab <c> 1 +0000",
        "a <bc> 2 +0000",
        "<only@email> 1700000000 +0530",
        "Name <a@b> <c@d> 10 +0100",
        "N <e> 99999999999999999999 +0100",
        "N <e>  12 +0100",
        "Tab\tName\t<\ttab@mail\t> 12 +1245",
        "N <e> 12 +0100 ",
    ];
    let infos: [&str; 25] = [
        "author Jonas Fonseca",
        "author-mail <fonseca@diku.dk>",
        "author-time 1138474660",
        "author-tz +0100",
        "committer C O Mitter",
        "committer-mail <c@x.y>",
        "committer-time 1138474661",
        "committer-tz -0730",
        concat!(
            "summary A summary that is much longer than the one hundred and twenty seven bytes which fit into the title ",
            "buffer of the blame commit structure, yes really"
        ),
        concat!("previous ", id!(), " old/path.c"),
        "previous short",
        concat!("previous ", id!()),
        "filename new/path.c",
        "boundary",
        "author-mail no-brackets",
        "author",
        "author ",
        "author-mail <>",
        "committer-mail <a>b>",
        "summary ",
        "filename ",
        "author-time x",
        "author-tz -1245",
        "authors x",
        "filename new/path.c",
    ];
    let sizes: [&str; 7] = ["  123", "45abc", "", "   ", "99999999999999999999999", " 7 8", "-5"];
    let mut commit = BlameCommit::default();
    let mut author = BString::new();
    let mut committer = BString::new();

    for (i, chunk) in chunks.iter().enumerate() {
        let mut header = ChunkHeader::default();
        let mut minus = 99;
        let mut plus = 99;
        let ok = parse_chunk_header(&mut header, chunk.as_bytes());
        let ok_minus = parse_chunk_lineno(&mut minus, chunk.as_bytes(), b'-' as i32);
        let ok_plus = parse_chunk_lineno(&mut plus, chunk.as_bytes(), b'+' as i32);

        bwrite!(
            d.out,
            "chunk %zu %d %lu %lu %lu %lu %d %lu %d %lu %u\n",
            i,
            ok,
            header.old.position,
            header.old.lines,
            header.new.position,
            header.new.lines,
            ok_minus,
            minus,
            ok_plus,
            plus,
            chunk_header_marker_length(chunk.as_bytes())
        );
    }
    for n in 0..5000 {
        let mut header = ChunkHeader::default();
        let kind = d.rnd_n(6);
        let a = d.rnd_n(100000);
        let b = d.rnd_n(300);
        let c = d.rnd_n(100000);
        let e = d.rnd_n(300);
        let line = if kind == 0 {
            bformat!("@@ -%u,%u +%u,%u @@ context", a, b, c, e)
        } else if kind == 1 {
            bformat!("@@ -%u +%u,%u @@", a, c, e)
        } else if kind == 2 {
            bformat!("@@ -%u,%u +%u @@", a, b, c)
        } else if kind == 3 {
            bformat!("@@@ -%u,%u -%u,%u +%u,%u @@@ x", a, b, c, e, a + c, b + e)
        } else if kind == 4 {
            bformat!("@@ -%u,%u  +%u,%u\t@@", a, b, c, e)
        } else {
            /* C evaluates the arguments right to left here (x86-64 gcc). */
            let sep2 = b" ,.+-"[d.rnd_n(5) as usize];
            let sep1 = b" ,.+-"[d.rnd_n(5) as usize];
            bformat!("@@ -%u%c%u +%u%c%u @@", a, sep1, b, c, sep2, e)
        };

        d.h_reset();
        d.h_int(parse_chunk_header(&mut header, &line) as i64);
        d.h_int(header.old.position as i64);
        d.h_int(header.old.lines as i64);
        d.h_int(header.new.position as i64);
        d.h_int(header.new.lines as i64);
        d.h_case("chunk-random", n, 500);
    }

    for (i, blame) in blames.iter().enumerate() {
        let mut header = BlameHeader { orig_lineno: 77, lineno: 77, group: 77, ..Default::default() };
        let ok = parse_blame_header(&mut header, blame.as_bytes());

        bwrite!(d.out, "blame %zu %d [%s] %zu %zu %zu\n", i, ok, header.id, header.orig_lineno, header.lineno, header.group);
    }

    for (i, line) in authors.iter().enumerate() {
        let mut ident = None;
        let mut time = Time { sec: 111, tz: 222 };

        parse_author_line(line.as_bytes(), Some(&mut ident), Some(&mut time));
        let ident = ident.unwrap();
        bwrite!(d.out, "author %zu [%s] [%s] [%s] %ld %d", i, ident.name, ident.email, ident.key, time.sec, time.tz);
        time.sec = 5;
        time.tz = 6;
        parse_author_line(line.as_bytes(), None, Some(&mut time));
        bwrite!(d.out, " %ld %d", time.sec, time.tz);
        let mut ident = None;
        parse_author_line(line.as_bytes(), Some(&mut ident), None);
        let ident = ident.unwrap();
        bwrite!(d.out, " %d\n", std::ptr::eq(ident, get_author(ident.name, ident.email)));
    }
    for n in 0..5000 {
        let mut ident = None;
        let mut time = Time { sec: 0, tz: 0 };
        let buf = d.gen_string();
        let len = buf.len();
        let kind = d.rnd_n(4);
        /* snprintf(line, 1024, ...): the test strings are far shorter. */
        let line = if kind == 0 {
            bformat!("%s", buf)
        } else if kind == 1 {
            /* C evaluates the arguments right to left here (x86-64 gcc). */
            let zone = d.rnd_n(10);
            let secs = d.rnd() as u32;
            let user = d.rnd_n(50);
            bformat!("%s <user%u@example.com> %u +0%u00", buf, user, secs, zone)
        } else if kind == 2 {
            let zone = d.rnd_n(13);
            let secs = d.rnd() as u32;
            let user = d.rnd_n(50);
            bformat!("Author %u <%s> %u -%02u30", user, buf, secs, zone)
        } else {
            bformat!("A U Thor <author@example.com> %s", buf)
        };

        parse_author_line(&line, Some(&mut ident), Some(&mut time));
        let ident = ident.unwrap();
        d.h_reset();
        d.h_str(ident.name);
        d.h_str(ident.email);
        d.h_str(ident.key);
        d.h_int(time.sec);
        d.h_int(time.tz as i64);
        d.h_int(len as i64);
        d.h_case("author-random", n, 250);
    }

    for (i, line) in infos.iter().enumerate() {
        let ok = parse_blame_info(&mut commit, &mut author, &mut committer, line.as_bytes());
        let ident_name = |ident: Option<&'static Ident>| ident.map_or(&b"-"[..], |ident| ident.name);
        let ident_email = |ident: Option<&'static Ident>| ident.map_or(&b"-"[..], |ident| ident.email);

        bwrite!(
            d.out,
            "info %zu %d [%s] [%s] [%s|%s] %ld %d [%s|%s] %ld %d [%s] [%s] [%s] [%s]\n",
            i,
            ok,
            author,
            committer,
            ident_name(commit.author),
            ident_email(commit.author),
            commit.author_time.sec,
            commit.author_time.tz,
            ident_name(commit.committer),
            ident_email(commit.committer),
            commit.commit_time.sec,
            commit.commit_time.tz,
            commit.title,
            commit.parent_id,
            commit.parent_filename.unwrap_or(b"-"),
            commit.filename.unwrap_or(b"-")
        );
    }

    for (i, size) in sizes.iter().enumerate() {
        bwrite!(d.out, "size %zu %zu\n", i, parse_size(size.as_bytes()));
    }

    {
        let path1 = get_path(b"some/path.c");
        let path2 = get_path(b"some/other.c");
        let ident1 = get_author(b"ab", b"c");
        let ident2 = get_author(b"b", b"ca");

        bwrite!(
            d.out,
            "caches %d %d [%s] [%s] %d [%s] [%s] [%s]\n",
            std::ptr::eq(path1, get_path(b"some/path.c")),
            std::ptr::eq(path1, path2),
            path1,
            get_path(b""),
            std::ptr::eq(ident1, ident2),
            ident2.name,
            ident2.email,
            ident2.key
        );
    }
}

/*
 * util.c
 */

fn setenv(name: &str, value: &str) {
    let name = std::ffi::CString::new(name).unwrap();
    let value = std::ffi::CString::new(value).unwrap();

    unsafe {
        libc::setenv(name.as_ptr(), value.as_ptr(), 1);
    }
}

fn leak(bytes: &[u8]) -> &'static [u8] {
    Box::leak(bytes.to_vec().into_boxed_slice())
}

fn leak_ident(name: &[u8], email: &[u8]) -> &'static Ident {
    Box::leak(Box::new(Ident { key: b"", name: leak(name), email: leak(email) }))
}

fn test_util(d: &mut Driver) {
    let modes: [libc::mode_t; 12] =
        [0o100644, 0o100755, 0o40000, 0o120000, 0o160000, 0, 0o100000, 0o140000, 0o100700, 0o100100, 0o644, 0o755];
    let file_sizes: [u64; 23] = [
        0,
        1,
        9,
        10,
        1023,
        1024,
        1025,
        1075,
        1126,
        1127,
        1536,
        10240,
        1048576,
        1048577,
        1073741824,
        1000000000000,
        1 << 50,
        1 << 60,
        1 << 63,
        !0,
        1153433,
        1100000,
        115343360,
    ];
    let names: [&[u8]; 15] = [
        b"Jonas Fonseca",
        b"jonas",
        b"Jonas D. Fonseca-Smith",
        b"  ",
        b"",
        b"\xc3\x86r\xc3\xb8sk\xc3\xb8bing \xc3\x85se",
        b"x@y.z",
        b"trailing lead \xe4",
        b"\xe4",
        b" . , - @ ",
        b"a.b.c.d",
        b"Dr. \xe5\xbc\xa0 \xe4\xbc\x9f (Wei)",
        b"First Last <not@parsed>",
        b"under_score name",
        b"tab\tseparated\tname",
    ];
    let secs: [i64; 30] = [
        1,
        59,
        1138474660,
        1500000000,
        1499999999,
        1500000001,
        1499999881,
        1499999880,
        1499992801,
        1499992800,
        1499827200,
        1498790400,
        1498790399,
        1496976000,
        1468464000,
        1468463999,
        1184640000,
        1500000120,
        1500007200,
        1600000000,
        253402300799,
        253402300800,
        4102444800,
        -1,
        -3155760000,
        2147483648,
        951782400,
        68169600,
        1509238800,
        1521939600,
    ];
    let tzs = [0, 3600, -3600, -19800, 27000, 45240, 360000, -360000];
    let dates = [Date::DEFAULT, Date::RELATIVE, Date::RELATIVE_COMPACT, Date::CUSTOM, Date::NO];
    let customs: [Option<&[u8]>; 13] = [
        None,
        Some(b"%Y-%m-%d"),
        Some(b"%a %b %e %H:%M:%S %Y %z"),
        Some(b"%z"),
        Some(b"%%z %Z|%Z"),
        Some(b"%s %j %Z"),
        Some(b""),
        Some(b"%Y%z%m%Z%d"),
        Some(b"%H:%M %z"),
        Some(b"%Y-%m-%d %H:%M"),
        Some(b"%F %T%z"),
        Some(b"plain"),
        Some(b"%C%y %G-%V %u"),
    ];
    let zones = ["UTC", "Europe/Berlin", "America/St_Johns", "Asia/Kolkata"];
    let idents = [Ident { key: b"k1", name: b"Zed", email: b"z@x" }, Ident { key: b"k2", name: b"Alpha", email: b"a@x" }];
    let mut long_name = [b'x'; 699];

    for (i, mode) in modes.iter().enumerate() {
        bwrite!(d.out, "mode %zu %s\n", i, mkmode(*mode));
    }

    d.h_reset();
    for i in 0..256 {
        d.h_str(mkstatus(i as u8, StatusLabel::NO));
        d.h_str(mkstatus(i as u8, StatusLabel::SHORT));
        d.h_str(mkstatus(i as u8, StatusLabel::LONG));
    }
    bwrite!(d.out, "status %016llx [%s] [%s]", d.fnv, mkstatus(b'M', StatusLabel::SHORT), mkstatus(b'M', StatusLabel::LONG));
    bwrite!(d.out, " [%s]", mkstatus(b'x', StatusLabel::LONG));
    bwrite!(d.out, " [%s]\n", mkstatus(0, StatusLabel::SHORT));

    for (i, size) in file_sizes.iter().enumerate() {
        bwrite!(d.out, "filesize %zu [%s]", i, mkfilesize(*size, FileSize::NO));
        bwrite!(d.out, " [%s]", mkfilesize(*size, FileSize::DEFAULT));
        bwrite!(d.out, " [%s]\n", mkfilesize(*size, FileSize::UNITS));
    }
    for n in 0..50000 {
        /* C evaluates rnd() >> rnd_n(64) left to right here (x86-64 gcc). */
        let value = d.rnd();
        let size = value >> d.rnd_n(64);

        d.h_reset();
        d.h_str(mkfilesize(size, FileSize::DEFAULT));
        d.h_str(mkfilesize(size, FileSize::UNITS));
        d.h_case("filesize-random", n, 1000);
    }

    for i in 0..names.len() + 3 {
        let cols = [0, 5, 10, 11];
        let name: &[u8] = if i < names.len() {
            names[i]
        } else {
            /* Long names: one word, many words, many multi-byte words. */
            if i == names.len() + 1 {
                for j in (3..long_name.len()).step_by(4) {
                    long_name[j] = b' ';
                }
            }
            if i == names.len() + 2 {
                let mut j = 0;
                while j + 4 < long_name.len() + 1 {
                    long_name[j..j + 4].copy_from_slice(b"\xe5\xbc\xa0 ");
                    j += 4;
                }
            }
            &long_name
        };
        /* snprintf(email, 2048, ...) */
        let email = bformat!("%s%s", name, if i % 2 != 0 { "@example.com" } else { "" });
        let ident = leak_ident(name, &email);

        bwrite!(d.out, "author-name %zu", i);
        for col in cols {
            for k in 0..=Author::EMAIL_USER as i32 {
                bwrite!(d.out, " [%s]", mkauthor(Some(ident), col, Author::from_i32(k)));
            }
        }
        bwrite!(d.out, " [%s]\n", mkauthor(None, 0, Author::FULL));
    }
    for n in 0..5000 {
        let buf = d.gen_string();
        let ident = leak_ident(&buf, &buf);

        d.h_reset();
        d.h_str(mkauthor(Some(ident), 0, Author::ABBREVIATED));
        d.h_str(mkauthor(Some(ident), 5, Author::FULL));
        d.h_str(mkauthor(Some(ident), 20, Author::FULL));
        d.h_str(mkauthor(Some(ident), 20, Author::EMAIL_USER));
        d.h_str(mkauthor(Some(ident), 5, Author::EMAIL));
        d.h_case("author-initials", n, 250);
    }

    bwrite!(
        d.out,
        "ident_compare %d %d %d %d %d\n",
        sign(ident_compare(Some(&idents[0]), Some(&idents[1]))),
        sign(ident_compare(Some(&idents[1]), Some(&idents[0]))),
        sign(ident_compare(Some(&idents[0]), Some(&idents[0]))),
        sign(ident_compare(None, Some(&idents[0]))),
        sign(ident_compare(Some(&idents[0]), None))
    );
    {
        let t1 = Time { sec: 1500000000, tz: 3600 };
        let t2 = Time { sec: 1500003600, tz: 0 };
        let t3 = Time { sec: 1500000000, tz: -7200 };
        let t4 = Time { sec: 6000000000, tz: 0 };

        bwrite!(
            d.out,
            "timecmp %d %d %d %d %d\n",
            timecmp(&t1, &t2),
            timecmp(&t1, &t3),
            timecmp(&t3, &t1),
            timecmp(&t2, &t2),
            timecmp(&t4, &t1)
        );
    }

    setenv("TEST_TIME_NOW", "1500000000");
    let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
    let mut tz = Timezone { tz_minuteswest: 7, tz_dsttime: 7 };
    bwrite!(d.out, "time_now %d", time_now(&mut now, Some(&mut tz)));
    bwrite!(d.out, " %ld %ld %d %d\n", now.tv_sec, now.tv_usec, tz.tz_minuteswest, tz.tz_dsttime);

    for zone in zones {
        setenv("TZ", zone);
        unsafe {
            libc::tzset();
        }
        for sec in secs {
            d.h_reset();
            for tz in tzs {
                for date in dates {
                    for local in [false, true] {
                        for (l, custom) in customs.iter().enumerate() {
                            let time = Time { sec, tz };
                            let text = mkdate(Some(&time), date, local, *custom);

                            d.h_str(text);
                            if d.verbose {
                                bwrite!(d.out, "date %s %ld %d %d %d %zu [%s]\n", zone, sec, tz, date as i32, local, l, text);
                            }
                        }
                    }
                }
            }
            bwrite!(d.out, "date %s %ld %016llx\n", zone, sec, d.fnv);
        }

        for n in 0..40000 {
            let kind = d.rnd_n(4);
            let sec: i64 = if kind == 0 {
                (d.rnd() >> 31) as i64
            } else if kind == 1 {
                (d.rnd() >> 24) as i64 - (1i64 << 39)
            } else {
                /* C evaluates rnd() >> rnd_n(40) left to right here (x86-64 gcc). */
                let value = d.rnd();
                let shift = d.rnd_n(40);
                1500000000 - (value >> shift >> 24) as i64 + d.rnd_n(100000) as i64
            };
            let time = Time { sec, tz: (d.rnd_n(105) as i32 - 48) * 900 };

            d.h_reset();
            d.h_str(mkdate(Some(&time), Date::DEFAULT, false, None));
            d.h_str(mkdate(Some(&time), Date::DEFAULT, true, None));
            d.h_str(mkdate(Some(&time), Date::RELATIVE, false, None));
            d.h_str(mkdate(Some(&time), Date::RELATIVE_COMPACT, true, None));
            d.h_str(mkdate(Some(&time), Date::CUSTOM, false, Some(b"%Y-%m-%dT%H:%M:%S%z")));
            d.h_case("date-random", n, 1000);
        }
    }
    {
        let mut time = Time { sec: 1500000000, tz: -7200 };

        bwrite!(d.out, "date-default [%s]", mkdate(Some(&time), Date::DEFAULT, false, None));
        bwrite!(d.out, " [%s]", mkdate(Some(&time), Date::DEFAULT, true, None));
        bwrite!(d.out, " [%s]", mkdate(Some(&time), Date::CUSTOM, false, Some(b"%a %d %b %Y %z")));
        time.sec -= 86400 * 3;
        bwrite!(d.out, " [%s]", mkdate(Some(&time), Date::RELATIVE, false, None));
        bwrite!(d.out, " [%s]", mkdate(Some(&time), Date::RELATIVE_COMPACT, false, None));
        time.sec += 86400 * 30;
        bwrite!(d.out, " [%s]", mkdate(Some(&time), Date::RELATIVE, false, None));
        bwrite!(d.out, " [%s]", mkdate(Some(&time), Date::RELATIVE_COMPACT, false, None));
        bwrite!(d.out, " [%s]", mkdate(None, Date::DEFAULT, false, None));
        time.sec = 0;
        bwrite!(d.out, " [%s]\n", mkdate(Some(&time), Date::DEFAULT, false, None));
    }

    bwrite!(d.out, "status-message [%s]", get_status_message(SUCCESS));
    bwrite!(d.out, " %d", error!("Error %d: %s", 42, "text") as i32);
    bwrite!(d.out, " [%s]", get_status_message(ERROR_CUSTOM_MESSAGE));
    bwrite!(d.out, " [%s]", get_status_message(SUCCESS));
    bwrite!(d.out, " %d", success!("Fine %s", "indeed") as i32);
    bwrite!(d.out, " [%s]", get_status_message(SUCCESS));
    bwrite!(d.out, " [%s]", get_status_message(SUCCESS));
    bwrite!(d.out, " [%s] [%s]\n", get_status_message(ERROR_OUT_OF_MEMORY), get_status_message(ERROR_UNMATCHED_QUOTATION));
    bwrite!(
        d.out,
        "digits %d %d %d %d %d %d %d\n",
        count_digits(0),
        count_digits(9),
        count_digits(10),
        count_digits(123456789012),
        apply_step(0.5, 10),
        apply_step(3.7, 10),
        apply_step(0.01, 10)
    );
}

#[test]
fn base_matches_c() {
    let files = [
        "main/emoji-test",
        "blob/wrap-lines-test",
        "tigrc/truncation-test",
        "log/pretty-format-test",
        "graph/20-tig-all-long-test",
        "tigrc/parse-test",
        "tigrc/view-column-test",
        "graph/15-many-merges-test",
    ];
    let mut d = Driver {
        out: Vec::new(),
        verbose: std::env::var_os("DIFF_VERBOSE").is_some(),
        rng_state: 88172645463325252,
        fnv: 0,
        block_hash: 0,
    };

    test_codepoints(&mut d);
    for file in files {
        test_utf8_file(&mut d, file);
    }
    test_utf8_random(&mut d);
    test_string(&mut d);
    test_types(&mut d);
    test_map(&mut d);
    test_parse(&mut d);
    test_util(&mut d);

    if let Some(path) = std::env::var_os("BASE_DIFF_OUT") {
        std::fs::write(path, &d.out).unwrap();
    }
    if d.verbose {
        /* The committed reference is the non-verbose output. */
        return;
    }

    let expected = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/c_base_diff.txt")).unwrap();
    let mut expected_lines = expected.split(|&c| c == b'\n');
    let mut lineno = 0;

    for line in d.out.split(|&c| c == b'\n') {
        let expected_line = expected_lines.next().unwrap_or(b"<end of file>");

        lineno += 1;
        /* Recorded with glibc: the strftime() of others has other results for years above 9999 and
         * for unknown conversions such as the `%+` that tig makes of `%%z`. */
        if cfg!(not(target_env = "gnu")) && line.starts_with(b"date") && expected_line.starts_with(b"date") {
            continue;
        }
        assert!(
            line == expected_line,
            "line {} differs from the C implementation\n   C: {}\nRust: {}",
            lineno,
            String::from_utf8_lossy(expected_line),
            String::from_utf8_lossy(line)
        );
    }
    assert!(expected_lines.next().is_none(), "the C output has more lines");
}
