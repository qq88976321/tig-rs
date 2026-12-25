/* Reference output for tests/base_c_diff.rs, produced by the upstream C implementation.
 *
 * Build against an upstream tig tree that has been built (object files present):
 *
 *   T=/path/to/upstream/tig
 *   cc -O1 -I$T -I$T/include -o cdriver cdriver.c $T/src/util.o $T/src/string.o \
 *      $T/src/parse.o $T/src/map.o $T/src/types.o $T/src/request.o \
 *      $T/compat/hashtab.o $T/compat/utf8proc.o
 *   ./cdriver $T/test > ../../tests/c_base_diff.txt
 *
 * Set DIFF_VERBOSE=1 (here and for the Rust test) to get one line per test case instead of
 * one hash per block.  tests/base_c_diff.rs mirrors this file statement by statement.
 */
#include "tig/tig.h"
#include "tig/util.h"
#include "tig/string.h"
#include "tig/parse.h"
#include "tig/map.h"
#include "tig/types.h"
#include "tig/request.h"
#include "compat/utf8proc.h"
#include <stdint.h>

static bool verbose;

/*
 * Deterministic random numbers and hashing.
 */

static uint64_t rng_state = 88172645463325252ULL;

static uint64_t
rnd(void)
{
	uint64_t x = rng_state;

	x ^= x >> 12;
	x ^= x << 25;
	x ^= x >> 27;
	rng_state = x;
	return x * 2685821657736338717ULL;
}

static unsigned
rnd_n(unsigned n)
{
	return (unsigned) ((rnd() >> 33) % n);
}

static uint64_t fnv;

static void
h_reset(void)
{
	fnv = 1469598103934665603ULL;
}

static void
h_bytes(const void *data, size_t len)
{
	const unsigned char *bytes = data;
	size_t i;

	for (i = 0; i < len; i++) {
		fnv ^= bytes[i];
		fnv *= 1099511628211ULL;
	}
}

static void
h_int(long long value)
{
	unsigned char bytes[8];
	int i;

	for (i = 0; i < 8; i++)
		bytes[i] = (unsigned char) ((unsigned long long) value >> (i * 8));
	h_bytes(bytes, 8);
}

static void
h_str(const char *str)
{
	if (!str)
		str = "";
	h_bytes(str, strlen(str));
	h_int(-1);
}

/* Print the hash of a block of test cases; in verbose mode every case is printed. */
static void
h_case(const char *section, long index, long block)
{
	static uint64_t block_hash;

	if (verbose) {
		printf("%s %ld %016llx\n", section, index, (unsigned long long) fnv);
		return;
	}
	block_hash = block_hash * 1099511628211ULL + fnv;
	if ((index + 1) % block == 0) {
		printf("%s %ld %016llx\n", section, index, (unsigned long long) block_hash);
		block_hash = 0;
	}
}

/*
 * Test strings.
 */

static size_t
enc(unsigned cp, unsigned char *buf)
{
	if (cp < 0x80) {
		buf[0] = cp;
		return 1;
	} else if (cp < 0x800) {
		buf[0] = 0xc0 | (cp >> 6);
		buf[1] = 0x80 | (cp & 0x3f);
		return 2;
	} else if (cp < 0x10000) {
		buf[0] = 0xe0 | (cp >> 12);
		buf[1] = 0x80 | ((cp >> 6) & 0x3f);
		buf[2] = 0x80 | (cp & 0x3f);
		return 3;
	} else {
		buf[0] = 0xf0 | (cp >> 18);
		buf[1] = 0x80 | ((cp >> 12) & 0x3f);
		buf[2] = 0x80 | ((cp >> 6) & 0x3f);
		buf[3] = 0x80 | (cp & 0x3f);
		return 4;
	}
}

static const unsigned ranges[][2] = {
	{ 0x80, 0x24f }, { 0x300, 0x36f }, { 0x370, 0x52f }, { 0x590, 0x6ff },
	{ 0x900, 0xdff }, { 0x1100, 0x11ff }, { 0x1e00, 0x1fff }, { 0x2000, 0x206f },
	{ 0x20d0, 0x20ff }, { 0x2100, 0x27bf }, { 0x2e80, 0x30ff }, { 0x4e00, 0x4eff },
	{ 0xac00, 0xacff }, { 0xd7b0, 0xd7ff }, { 0xd800, 0xdfff }, { 0xfe00, 0xfe0f },
	{ 0xfe30, 0xfe6f }, { 0xff00, 0xffef }, { 0x1f1e6, 0x1f1ff }, { 0x1f300, 0x1f64f },
	{ 0x1f900, 0x1faff }, { 0x1f3fb, 0x1f3ff }, { 0xe0000, 0xe01ef }, { 0x1, 0x10ffff },
	{ 0x10400, 0x1044f }, { 0x1e900, 0x1e943 }, { 0x200b, 0x200f },
};

static unsigned
gen_cp(void)
{
	const unsigned *range = ranges[rnd_n(ARRAY_SIZE(ranges))];

	return range[0] + rnd_n(range[1] - range[0] + 1);
}

/* Fills buf with a NUL-terminated test string without embedded NULs. */
static size_t
gen_string(unsigned char *buf)
{
	unsigned kind = rnd_n(8);
	unsigned len = rnd_n(40);
	size_t n = 0;
	unsigned i, r, c;

	for (i = 0; i < len; i++) {
		switch (kind) {
		case 0:
			buf[n++] = 0x20 + rnd_n(0x5f);
			break;
		case 1:
			r = rnd_n(10);
			if (r == 0)
				buf[n++] = '\t';
			else if (r == 1)
				buf[n++] = 1 + rnd_n(31);
			else if (r == 2)
				buf[n++] = 0x7f;
			else
				buf[n++] = 0x20 + rnd_n(0x5f);
			break;
		case 2:
			buf[n++] = 1 + rnd_n(255);
			break;
		case 3:
			n += enc(gen_cp(), buf + n);
			break;
		case 4:
			r = rnd_n(8);
			if (r < 2)
				n += enc(gen_cp(), buf + n);
			else if (r == 2)
				buf[n++] = '\t';
			else
				buf[n++] = 0x20 + rnd_n(0x5f);
			break;
		case 5:
			c = enc(gen_cp(), buf + n);
			if (c > 1 && rnd_n(3) == 0)
				c--;
			n += c;
			if (rnd_n(8) == 0)
				buf[n++] = 0x80 + rnd_n(0x80);
			break;
		case 6:
			r = rnd_n(12);
			if (r == 0)
				n += enc(gen_cp(), buf + n);
			else if (r == 1)
				buf[n++] = 'A' + rnd_n(26);
			else
				buf[n++] = 'a' + rnd_n(26);
			break;
		default:
			r = rnd_n(8);
			if (r == 0) {
				buf[n++] = " .-@_,'\t"[rnd_n(8)];
			} else if (r == 1) {
				n += enc(gen_cp(), buf + n);
			} else {
				c = 'a' + rnd_n(26);
				if (rnd_n(5) == 0)
					c -= 32;
				buf[n++] = c;
			}
			break;
		}
	}

	buf[n] = 0;
	return n;
}

/*
 * string.c
 */

static void
hash_utf8_string(const char *s, size_t len)
{
	static const size_t skips[] = { 0, 1, 2, 5 };
	static const size_t max_widths[] = { 0, 1, 2, 3, 7, 20 };
	static const int tab_sizes[] = { 1, 3, 8 };
	char dst[256];
	size_t a, b, c, pos;
	int reserve;

	h_int(utf8_width(s));
	h_int(utf8_string_contains_uppercase(s));
	h_int(utf8_char_length(s));
	h_int(utf8_to_unicode(s, len));
	h_int(utf8_to_unicode(s, len < 2 ? len : 2));
	h_int(unicode_width(utf8_to_unicode(s, len), 8));

	for (a = 0; a < ARRAY_SIZE(skips); a++)
	for (b = 0; b < ARRAY_SIZE(max_widths); b++)
	for (reserve = 0; reserve < 2; reserve++)
	for (c = 0; c < ARRAY_SIZE(tab_sizes); c++) {
		const char *start = s;
		int width, trimmed;
		size_t ret = utf8_length(&start, len, skips[a], &width, max_widths[b], &trimmed, reserve, tab_sizes[c]);

		/* A "negative" size_t is 0 in the port; see utf8_length() in string.rs. */
		h_int((ssize_t) ret < 0 ? 0 : (long long) ret);
		h_int(start - s);
		h_int(width);
		h_int(trimmed);
	}

	h_int(utf8_width_of(s, len / 2, -1));
	h_int(utf8_width_of(s, len / 2, 3));
	h_int(utf8_width_max(s, 5));

	pos = string_expand(dst, 64, s, len, 8);
	h_int(pos);
	h_str(dst);
	pos = string_expand(dst, 16, s, -1, 3);
	h_int(pos);
	h_str(dst);
	pos = string_expand(dst, sizeof(dst), s, len / 2, 1);
	h_int(pos);
	h_str(dst);
}

static void
test_codepoints(void)
{
	unsigned cp;

	h_reset();
	for (cp = 0; cp < 0x110000; cp++) {
		unsigned char buf[8];
		size_t len = enc(cp, buf);

		buf[len] = 0;
		h_int(utf8proc_charwidth(cp));
		h_int(utf8proc_get_property(cp)->category == UTF8PROC_CATEGORY_LU);
		h_int(unicode_width(cp, 8));
		h_int(utf8_to_unicode((const char *) buf, len));
		h_int(utf8_char_length((const char *) buf));
		h_int(utf8_width((const char *) buf));
		h_int(utf8_string_contains_uppercase((const char *) buf));
		if ((cp & 0xfff) == 0xfff) {
			printf("cps %06x %016llx\n", cp, (unsigned long long) fnv);
			h_reset();
		}
	}
	printf("width-invalid %d %d %d %d\n", unicode_width(0x110000, 8), unicode_width(0xffffffffUL, 8),
	       unicode_width(0x100000041UL, 8), unicode_width(0x80000000UL, 8));
}

static void
test_utf8_random(void)
{
	unsigned char buf[512];
	long i;

	for (i = 0; i < 20000; i++) {
		size_t len = gen_string(buf);

		h_reset();
		hash_utf8_string((const char *) buf, len);
		h_case("utf8", i, 100);
	}
}

static void
test_utf8_file(const char *dir, const char *name)
{
	char path[SIZEOF_STR];
	char *line = NULL;
	size_t size = 0;
	ssize_t len;
	long lines = 0;
	FILE *file;

	snprintf(path, sizeof(path), "%s/%s", dir, name);
	file = fopen(path, "r");
	if (!file)
		die("Failed to open %s", path);

	h_reset();
	while ((len = getline(&line, &size, file)) > 0) {
		if (line[len - 1] == '\n')
			line[--len] = 0;
		if (strlen(line) != len)
			continue;
		hash_utf8_string(line, len);
		lines++;
		if (verbose)
			printf("file %s %ld %016llx\n", name, lines, (unsigned long long) fnv);
	}
	printf("file %s %ld %016llx\n", name, lines, (unsigned long long) fnv);
	free(line);
	fclose(file);
}

static int
sign(int value)
{
	return value < 0 ? -1 : value > 0;
}

static void
test_string(void)
{
	static const char *revs[] = {
		"", "abc def", "0123456789012345678901234567890123456789abc def",
		"0123456789012345678901234567890123456789", "  x", "a\tb", "1234567",
	};
	static const char *commit_lines[] = {
		"commit 0123456789012345678901234567890123456789", "commit -1234 5678",
		"commit <<<abcdef0 rest", "commit ", "commit ---",
	};
	static const char *numbers[] = {
		"", "0", "12345", "12a45", " 1", "0123456", "012345", "abcdef0", "ABCDEF0123",
		"0123456789abcdef0123456789abcdef01234567", "0123456789abcdef0123456789abcdef012345678",
		"g123456",
	};
	static const char *trims[] = { "", " ", "  ", "a", " a", "a ", "  a b \n", "\t\n", "x \t\r\n ", " \v\fy" };
	unsigned char buf1[512], buf2[512];
	char dst[SIZEOF_STR];
	size_t i, pos;
	long n;

	for (i = 0; i < ARRAY_SIZE(revs); i++) {
		strcpy(dst, "unchanged");
		string_copy_rev(dst, revs[i]);
		printf("rev %zu [%s]\n", i, dst);
	}
	for (i = 0; i < ARRAY_SIZE(commit_lines); i++) {
		strcpy(dst, "unchanged");
		string_copy_rev_from_commit_line(dst, commit_lines[i]);
		printf("commit-line %zu [%s]\n", i, dst);
	}
	for (i = 0; i < ARRAY_SIZE(numbers); i++)
		printf("number %zu %d %d\n", i, string_isnumber(numbers[i]), iscommit(numbers[i]));
	for (i = 0; i < ARRAY_SIZE(trims); i++) {
		char copy[32];

		strcpy(copy, trims[i]);
		printf("trim %zu [%s]", i, string_trim(copy));
		strcpy(copy, trims[i]);
		printf(" [%s]\n", string_trim_end(copy));
	}

	printf("suffixcmp %d %d %d %d %d %d\n",
	       sign(suffixcmp("diff-highlight.perl", -1, ".perl")), sign(suffixcmp("refs/tags/v1^{}", 15, "^{}")),
	       sign(suffixcmp("^{}", 3, "^{}")), sign(suffixcmp("abc", -1, "")),
	       sign(suffixcmp("abcdef", 3, "bc")), sign(suffixcmp("abcdef", 3, "ef")));

	pos = 0;
	printf("nformat %d", string_nformat(dst, 8, &pos, "%s", "abc"));
	printf(" %d", string_nformat(dst, 8, &pos, "%d", 0));
	printf(" %d", string_nformat(dst, 8, &pos, "%s", "defgh"));
	printf(" [%s] %zu", dst, pos);
	printf(" %d", string_nformat(dst, 8, &pos, "%s", ""));
	printf(" [%s] %zu\n", dst, pos);

	for (n = 0; n < 20000; n++) {
		size_t len1 = gen_string(buf1);
		size_t len2 = gen_string(buf2);

		/* Make related version-like strings most of the time. */
		if (n % 4) {
			unsigned a = rnd_n(30), b = rnd_n(30), c = rnd_n(3), d = rnd_n(3);

			len1 = sprintf((char *) buf1, "v%u.%u%s", rnd_n(3), a, c == 0 ? "" : c == 1 ? "-rc1" : ".0");
			len2 = sprintf((char *) buf2, "v%u.%u%s", rnd_n(3), b, d == 0 ? "" : d == 1 ? "-rc2" : ".10");
		}
		h_reset();
		h_int(strcmp_numeric((const char *) buf1, (const char *) buf2));
		h_int(strcmp_numeric((const char *) buf2, (const char *) buf1));
		h_int(strcmp_numeric((const char *) buf1, (const char *) buf1));
		h_int(len1 + len2);
		h_case("strcmp_numeric", n, 500);
	}
}

/*
 * types.c, request.c
 */

static bool
request_visitor(void *data, const struct request_info *req_info, const char *group)
{
	char name[SIZEOF_STR];
	size_t i;

	enum_name_copy(name, sizeof(name), req_info->name);
	h_int(get_request(req_info->name));
	h_int(get_request(name));
	h_str(get_request_name(req_info->request));
	for (i = 0; name[i]; i++)
		if (i % 3 == 0)
			name[i] = ascii_toupper(name[i]);
	h_int(get_request(name));
	name[i] = 'x';
	name[i + 1] = 0;
	h_int(get_request(name));
	h_str(group);
	return true;
}

static void
test_types(void)
{
	static const char *enums[] = { "author", "commit_order", "date", "file_size", "filename", "graphic",
		"graph_display", "ignore_case", "ignore_space", "vertical_split", "view_column_type",
		"reference_type", "refresh_mode", "status_label" };
	static const char *names[] = { "no", "NO", "relative-compact", "RELATIVE_COMPACT", "Relative_compact",
		"relative compact", "relative-compac", "relative-compactx", "", "full", "email-user", "utf-8",
		"UTF_8", "default", "auto", "units", "always", "some", "at-eol", "commit_title", "line-number" };
	char buf[SIZEOF_STR];
	size_t i, j;

	h_reset();
	foreach_request(request_visitor, NULL);
	printf("requests %016llx\n", (unsigned long long) fnv);
	printf("request-names %d %d %d %d [%s] [%s] [%s]\n", get_request(""), get_request("quit"),
	       get_request("view-main"), get_request("nonexistent"),
	       get_request_name(REQ_UNKNOWN), get_request_name(REQ_RUN_REQUESTS + 3), get_request_name(REQ_NONE));

	for (i = 0; i < ARRAY_SIZE(enums); i++) {
		const struct enum_map *map = find_enum_map(enums[i]);

		printf("enum %s", enums[i]);
		for (j = 0; j < ARRAY_SIZE(names); j++) {
			int value = -1;

			if (map_enum_do(map->entries, map->size, &value, names[j]))
				printf(" %zu=%d", j, value);
		}
		for (j = 0; j < map->size; j++)
			printf(" %s", enum_name(map->entries[j].name));
		printf("\n");
	}
	printf("enum-missing %d\n", find_enum_map("nonexistent") == NULL);

	printf("enum_name [%s]", enum_name("FOO_Bar-baz"));
	printf(" [%s]", enum_name(""));
	printf(" %d [%s]", enum_name_copy(buf, 5, "LONG_NAME"), buf);
	printf(" %d [%s]", enum_name_prefixed(buf, sizeof(buf), "main", "DATE_Display"), buf);
	printf(" %d [%s]\n", enum_name_prefixed(buf, sizeof(buf), "", "Line_Number"), buf);
	printf("enum_compare %d %d %d %d %d %d\n",
	       sign(string_enum_compare("Diff-Header", "DIFF_HEADER", 11)), sign(string_enum_compare("abc", "abd", 3)),
	       sign(string_enum_compare("abc", "abd", 2)), sign(string_enum_compare("a-c", "a_c", 3)),
	       sign(string_enum_compare("a-c", "abc", 3)), sign(string_enum_compare("b", "a", 1)));
}

/*
 * map.c
 */

struct entry {
	char key[40];
	int value;
};

DEFINE_STRING_MAP(ops_map, struct entry *, key, 32)
DEFINE_STRING_MAP(name_map, struct entry *, key, 16)

static bool
map_visitor(void *data, void *value)
{
	struct entry *entry = value;
	long *count = data;

	h_str(entry->key);
	h_int(entry->value);
	(*count)++;
	return true;
}

static bool
map_print_visitor(void *data, void *value)
{
	struct entry *entry = value;
	long *count = data;

	printf(" %s", entry->key);
	return ++(*count) < 12;
}

static void
test_map(void)
{
	char key[40];
	long i, count;

	for (i = 0; i < 40000; i++) {
		unsigned r = rnd_n(10);
		unsigned id = rnd_n(1 + i / 4);
		struct entry *entry;
		void **slot;

		snprintf(key, sizeof(key), "%s%x", id % 3 ? "refs/heads/topic-" : "", id * 2654435761u);

		if (r < 6) {
			slot = string_map_put_to(&ops_map, key);
			if (!*slot) {
				entry = calloc(1, sizeof(*entry));
				strcpy(entry->key, key);
				*slot = entry;
			} else {
				entry = *slot;
				entry->value++;
			}
		} else if (r < 8) {
			entry = string_map_remove(&ops_map, key);
			h_reset();
			h_int(entry ? entry->value : -1);
			free(entry);
			h_case("map-remove", i, 1000000);
		} else if (r == 8) {
			entry = string_map_get(&ops_map, key);
			slot = string_map_get_at(&ops_map, key);
			h_reset();
			h_int(entry ? entry->value : -1);
			h_int(slot ? ((struct entry *) *slot)->value : -1);
			h_case("map-get", i, 1000000);
		} else if (rnd_n(2500) == 0) {
			string_map_clear(&ops_map);
		}

		if (i % 250 == 249) {
			h_reset();
			count = 0;
			string_map_foreach(&ops_map, map_visitor, &count);
			printf("map %ld %ld %016llx\n", i, count, (unsigned long long) fnv);
		}
	}

	/* Insert only, like refs_by_name. */
	for (i = 0; i < 5000; i++) {
		unsigned kind = rnd_n(4);
		struct entry *entry = calloc(1, sizeof(*entry));

		if (kind == 0)
			snprintf(key, sizeof(key), "v%u.%u.%u", rnd_n(4), rnd_n(40), rnd_n(20));
		else if (kind == 1)
			snprintf(key, sizeof(key), "origin/topic-%u", rnd_n(3000));
		else if (kind == 2)
			snprintf(key, sizeof(key), "feature/%x", (unsigned) rnd());
		else
			snprintf(key, sizeof(key), "branch-%u", (unsigned) i);
		strcpy(entry->key, key);
		entry->value = i;
		string_map_put(&name_map, key, entry);

		if (i < 100 || i % 100 == 99) {
			h_reset();
			count = 0;
			string_map_foreach(&name_map, map_visitor, &count);
			printf("names %ld %ld %016llx\n", i, count, (unsigned long long) fnv);
		}
	}
	count = 0;
	printf("names-first");
	string_map_foreach(&name_map, map_print_visitor, &count);
	printf("\n");
	printf("map-hash %u %u %u\n", string_map_hash_helper(""), string_map_hash_helper("refs/heads/master"),
	       string_map_hash_helper("\xff\xfe high bytes"));
}

/*
 * parse.c
 */

#define ID "0123456789abcdef0123456789abcdef01234567"

static void
test_parse(void)
{
	static const char *chunks[] = {
		"@@ -1,2 +3,4 @@", "@@ -1 +1 @@ foo", "@@@ -1,2 -3,4 +5,6 @@@", "@@ -0,0 +1,10 @@",
		"@@ -12,5 +14 @@ ctx", "@@ - +1 @@", "@@ -5,x +1 @@", "@@ -18446744073709551616,1 +2 @@",
		"@@ -1,2+3,4 @@", "@@@@ -1 -1 -1 +1 @@@@", "foo", "@@", "@@ -1  ,2 +3 @@", "@@ -1,2 +3,4",
		"@@ -1,2", "@@ -1,2 3,4 @@", "@@ -1,-2 +3 @@", "@@ - 7,2 + 8,3 @@", "@@@ -1,2 -3,4 +5,6", "",
		"@@ -4294967296,4294967297 +8589934592,1 @@", "@@@ -10 -20,0 +30,5 @@@ int main()",
		"@@ -1,2 +3,", "@@ -1,2 +", "@@ -+5 +6 @@",
	};
	static const char *blames[] = {
		ID " 12 34 5", ID " 12 34", ID " 12", ID "x12 34", ID, "0123 1 2 3", ID "  12 34",
		ID " 1 2 x", ID " 007 08 09 trailing", ID " 1 x 3", ID " 4294967295 2147483647 1",
		ID " 1", ID " 12 34 ", "", ID "89 12 34 5",
	};
	static const char *authors[] = {
		"Jonas Fonseca <fonseca@diku.dk> 1138474660 +0100", " <email@address.tld> 1138474660 +0100",
		"Name <> 123 -0730", "<> 1 +0000", "", "   ", "Name Only", "Name <email", "Name email> 5 +0100",
		"A > B < C 77 +0200", "N <e> 1138474660", "N <e> 1138474660 +01000", "N <e>1138474660 +0100",
		"  Spaces  Name   <  sp@ce  >   99 +0900", "N <e> -5 -0800", "N <e> abc +0100",
		"Jonas Fonseca <fonseca@diku.dk> 1138474660 +0100", "ab <c> 1 +0000", "a <bc> 2 +0000",
		"<only@email> 1700000000 +0530", "Name <a@b> <c@d> 10 +0100", "N <e> 99999999999999999999 +0100",
		"N <e>  12 +0100", "Tab\tName\t<\ttab@mail\t> 12 +1245", "N <e> 12 +0100 ",
	};
	static const char *infos[] = {
		"author Jonas Fonseca", "author-mail <fonseca@diku.dk>", "author-time 1138474660", "author-tz +0100",
		"committer C O Mitter", "committer-mail <c@x.y>", "committer-time 1138474661", "committer-tz -0730",
		"summary A summary that is much longer than the one hundred and twenty seven bytes which fit into the title "
		"buffer of the blame commit structure, yes really",
		"previous " ID " old/path.c", "previous short", "previous " ID, "filename new/path.c", "boundary",
		"author-mail no-brackets", "author", "author ", "author-mail <>", "committer-mail <a>b>",
		"summary ", "filename ", "author-time x", "author-tz -1245", "authors x", "filename new/path.c",
	};
	static const char *sizes[] = { "  123", "45abc", "", "   ", "99999999999999999999999", " 7 8", "-5" };
	struct blame_commit commit;
	char author[SIZEOF_STR] = "";
	char committer[SIZEOF_STR] = "";
	unsigned char buf[512];
	size_t i;
	long n;

	for (i = 0; i < ARRAY_SIZE(chunks); i++) {
		struct chunk_header header;
		unsigned long minus = 99, plus = 99;
		bool ok = parse_chunk_header(&header, chunks[i]);
		bool ok_minus = parse_chunk_lineno(&minus, chunks[i], '-');
		bool ok_plus = parse_chunk_lineno(&plus, chunks[i], '+');

		printf("chunk %zu %d %lu %lu %lu %lu %d %lu %d %lu %u\n", i, ok, header.old.position, header.old.lines,
		       header.new.position, header.new.lines, ok_minus, minus, ok_plus, plus,
		       chunk_header_marker_length(chunks[i]));
	}
	for (n = 0; n < 5000; n++) {
		struct chunk_header header;
		char line[256];
		unsigned kind = rnd_n(6);
		unsigned a = rnd_n(100000), b = rnd_n(300), c = rnd_n(100000), d = rnd_n(300);

		if (kind == 0)
			snprintf(line, sizeof(line), "@@ -%u,%u +%u,%u @@ context", a, b, c, d);
		else if (kind == 1)
			snprintf(line, sizeof(line), "@@ -%u +%u,%u @@", a, c, d);
		else if (kind == 2)
			snprintf(line, sizeof(line), "@@ -%u,%u +%u @@", a, b, c);
		else if (kind == 3)
			snprintf(line, sizeof(line), "@@@ -%u,%u -%u,%u +%u,%u @@@ x", a, b, c, d, a + c, b + d);
		else if (kind == 4)
			snprintf(line, sizeof(line), "@@ -%u,%u  +%u,%u\t@@", a, b, c, d);
		else
			snprintf(line, sizeof(line), "@@ -%u%c%u +%u%c%u @@", a, " ,.+-"[rnd_n(5)], b, c, " ,.+-"[rnd_n(5)], d);

		h_reset();
		h_int(parse_chunk_header(&header, line));
		h_int(header.old.position);
		h_int(header.old.lines);
		h_int(header.new.position);
		h_int(header.new.lines);
		h_case("chunk-random", n, 500);
	}

	for (i = 0; i < ARRAY_SIZE(blames); i++) {
		struct blame_header header;
		bool ok;

		memset(&header, 0, sizeof(header));
		header.orig_lineno = header.lineno = header.group = 77;
		ok = parse_blame_header(&header, blames[i]);
		printf("blame %zu %d [%s] %zu %zu %zu\n", i, ok, header.id, header.orig_lineno, header.lineno, header.group);
	}

	for (i = 0; i < ARRAY_SIZE(authors); i++) {
		const struct ident *ident = NULL;
		struct time time = { 111, 222 };
		char line[256];

		strcpy(line, authors[i]);
		parse_author_line(line, &ident, &time);
		printf("author %zu [%s] [%s] [%s] %ld %d", i, ident->name, ident->email, ident->key, (long) time.sec, time.tz);
		strcpy(line, authors[i]);
		time.sec = 5;
		time.tz = 6;
		parse_author_line(line, NULL, &time);
		printf(" %ld %d", (long) time.sec, time.tz);
		strcpy(line, authors[i]);
		parse_author_line(line, &ident, NULL);
		printf(" %d\n", ident == get_author(ident->name, ident->email));
	}
	for (n = 0; n < 5000; n++) {
		const struct ident *ident = NULL;
		struct time time = { 0, 0 };
		char line[1024];
		size_t len = gen_string(buf);
		unsigned kind = rnd_n(4);

		if (kind == 0)
			snprintf(line, sizeof(line), "%s", (char *) buf);
		else if (kind == 1)
			snprintf(line, sizeof(line), "%s <user%u@example.com> %u +0%u00", (char *) buf, rnd_n(50), (unsigned) rnd(), rnd_n(10));
		else if (kind == 2)
			snprintf(line, sizeof(line), "Author %u <%s> %u -%02u30", rnd_n(50), (char *) buf, (unsigned) rnd(), rnd_n(13));
		else
			snprintf(line, sizeof(line), "A U Thor <author@example.com> %s", (char *) buf);

		parse_author_line(line, &ident, &time);
		h_reset();
		h_str(ident->name);
		h_str(ident->email);
		h_str(ident->key);
		h_int(time.sec);
		h_int(time.tz);
		h_int(len);
		h_case("author-random", n, 250);
	}

	memset(&commit, 0, sizeof(commit));
	for (i = 0; i < ARRAY_SIZE(infos); i++) {
		char line[512];
		bool ok;

		strcpy(line, infos[i]);
		ok = parse_blame_info(&commit, author, committer, line);
		printf("info %zu %d [%s] [%s] [%s|%s] %ld %d [%s|%s] %ld %d [%s] [%s] [%s] [%s]\n", i, ok,
		       author, committer,
		       commit.author ? commit.author->name : "-", commit.author ? commit.author->email : "-",
		       (long) commit.author_time.sec, commit.author_time.tz,
		       commit.committer ? commit.committer->name : "-", commit.committer ? commit.committer->email : "-",
		       (long) commit.commit_time.sec, commit.commit_time.tz,
		       commit.title, commit.parent_id,
		       commit.parent_filename ? commit.parent_filename : "-", commit.filename ? commit.filename : "-");
	}

	for (i = 0; i < ARRAY_SIZE(sizes); i++)
		printf("size %zu %zu\n", i, parse_size(sizes[i]));

	{
		const char *path1 = get_path("some/path.c");
		const char *path2 = get_path("some/other.c");
		const struct ident *ident1 = get_author("ab", "c");
		const struct ident *ident2 = get_author("b", "ca");

		printf("caches %d %d [%s] [%s] %d [%s] [%s] [%s]\n", path1 == get_path("some/path.c"), path1 == path2,
		       path1, get_path(""), ident1 == ident2, ident2->name, ident2->email, ident2->key);
	}
}

/*
 * util.c
 */

static const char *
str(const char *text)
{
	return text ? text : "";
}

static void
test_util(void)
{
	static const mode_t modes[] = { 0100644, 0100755, 040000, 0120000, 0160000, 0, 0100000, 0140000, 0100700, 0100100, 0644, 0755 };
	static const unsigned long file_sizes[] = {
		0, 1, 9, 10, 1023, 1024, 1025, 1075, 1126, 1127, 1536, 10240, 1048576, 1048577, 1073741824UL, 1000000000000UL,
		1UL << 50, 1UL << 60, 1UL << 63, ~0UL, 1153433, 1100000, 115343360,
	};
	static const char *names[] = {
		"Jonas Fonseca", "jonas", "Jonas D. Fonseca-Smith", "  ", "", "\xc3\x86r\xc3\xb8sk\xc3\xb8""bing \xc3\x85se",
		"x@y.z", "trailing lead \xe4", "\xe4", " . , - @ ", "a.b.c.d", "Dr. \xe5\xbc\xa0 \xe4\xbc\x9f (Wei)",
		"First Last <not@parsed>", "under_score name", "tab\tseparated\tname",
	};
	static const time_t secs[] = {
		1, 59, 1138474660, 1500000000, 1499999999, 1500000001, 1499999881, 1499999880, 1499992801, 1499992800,
		1499827200, 1498790400, 1498790399, 1496976000, 1468464000, 1468463999, 1184640000, 1500000120, 1500007200,
		1600000000, 253402300799, 253402300800, 4102444800, -1, -3155760000, 2147483648, 951782400, 68169600,
		1509238800, 1521939600,
	};
	static const int tzs[] = { 0, 3600, -3600, -19800, 27000, 45240, 360000, -360000 };
	static const enum date dates[] = { DATE_DEFAULT, DATE_RELATIVE, DATE_RELATIVE_COMPACT, DATE_CUSTOM, DATE_NO };
	static const char *customs[] = {
		NULL, "%Y-%m-%d", "%a %b %e %H:%M:%S %Y %z", "%z", "%%z %Z|%Z", "%s %j %Z", "", "%Y%z%m%Z%d",
		"%H:%M %z", "%Y-%m-%d %H:%M", "%F %T%z", "plain", "%C%y %G-%V %u",
	};
	static const char *zones[] = { "UTC", "Europe/Berlin", "America/St_Johns", "Asia/Kolkata" };
	static struct ident idents[2] = { { "k1", "Zed", "z@x" }, { "k2", "Alpha", "a@x" } };
	char long_name[700];
	struct timeval now;
	struct timezone tz;
	size_t i, j, k, l, z;
	int local;
	long n;

	for (i = 0; i < ARRAY_SIZE(modes); i++)
		printf("mode %zu %s\n", i, mkmode(modes[i]));

	h_reset();
	for (i = 0; i < 256; i++) {
		h_str(mkstatus(i, STATUS_LABEL_NO));
		h_str(mkstatus(i, STATUS_LABEL_SHORT));
		h_str(mkstatus(i, STATUS_LABEL_LONG));
	}
	printf("status %016llx [%s] [%s]", (unsigned long long) fnv, mkstatus('M', STATUS_LABEL_SHORT),
	       mkstatus('M', STATUS_LABEL_LONG));
	printf(" [%s]", mkstatus('x', STATUS_LABEL_LONG));
	printf(" [%s]\n", mkstatus(0, STATUS_LABEL_SHORT));

	for (i = 0; i < ARRAY_SIZE(file_sizes); i++) {
		printf("filesize %zu [%s]", i, str(mkfilesize(file_sizes[i], FILE_SIZE_NO)));
		printf(" [%s]", str(mkfilesize(file_sizes[i], FILE_SIZE_DEFAULT)));
		printf(" [%s]\n", str(mkfilesize(file_sizes[i], FILE_SIZE_UNITS)));
	}
	for (n = 0; n < 50000; n++) {
		unsigned long size = rnd() >> rnd_n(64);

		h_reset();
		h_str(mkfilesize(size, FILE_SIZE_DEFAULT));
		h_str(mkfilesize(size, FILE_SIZE_UNITS));
		h_case("filesize-random", n, 1000);
	}

	memset(long_name, 'x', sizeof(long_name) - 1);
	long_name[sizeof(long_name) - 1] = 0;
	for (i = 0; i < ARRAY_SIZE(names) + 3; i++) {
		static const int cols[] = { 0, 5, 10, 11 };
		struct ident ident;
		char email[2048];

		if (i < ARRAY_SIZE(names)) {
			ident.name = names[i];
		} else {
			/* Long names: one word, many words, many multi-byte words. */
			if (i == ARRAY_SIZE(names) + 1)
				for (j = 3; j < sizeof(long_name) - 1; j += 4)
					long_name[j] = ' ';
			if (i == ARRAY_SIZE(names) + 2)
				for (j = 0; j + 4 < sizeof(long_name); j += 4)
					memcpy(long_name + j, "\xe5\xbc\xa0 ", 4);
			ident.name = long_name;
		}
		snprintf(email, sizeof(email), "%s%s", ident.name, i % 2 ? "@example.com" : "");
		ident.email = email;
		ident.key = "";

		printf("author-name %zu", i);
		for (j = 0; j < ARRAY_SIZE(cols); j++)
			for (k = 0; k <= AUTHOR_EMAIL_USER; k++)
				printf(" [%s]", str(mkauthor(&ident, cols[j], k)));
		printf(" [%s]\n", str(mkauthor(NULL, 0, AUTHOR_FULL)));
	}
	for (n = 0; n < 5000; n++) {
		unsigned char buf[512];
		struct ident ident;

		gen_string(buf);
		ident.name = ident.email = ident.key = (char *) buf;
		h_reset();
		h_str(mkauthor(&ident, 0, AUTHOR_ABBREVIATED));
		h_str(mkauthor(&ident, 5, AUTHOR_FULL));
		h_str(mkauthor(&ident, 20, AUTHOR_FULL));
		h_str(mkauthor(&ident, 20, AUTHOR_EMAIL_USER));
		h_str(mkauthor(&ident, 5, AUTHOR_EMAIL));
		h_case("author-initials", n, 250);
	}

	printf("ident_compare %d %d %d %d %d\n", sign(ident_compare(&idents[0], &idents[1])),
	       sign(ident_compare(&idents[1], &idents[0])), sign(ident_compare(&idents[0], &idents[0])),
	       sign(ident_compare(NULL, &idents[0])), sign(ident_compare(&idents[0], NULL)));
	{
		struct time t1 = { 1500000000, 3600 }, t2 = { 1500003600, 0 }, t3 = { 1500000000, -7200 };
		struct time t4 = { 6000000000, 0 };

		printf("timecmp %d %d %d %d %d\n", timecmp(&t1, &t2), timecmp(&t1, &t3), timecmp(&t3, &t1),
		       timecmp(&t2, &t2), timecmp(&t4, &t1));
	}

	setenv("TEST_TIME_NOW", "1500000000", 1);
	tz.tz_minuteswest = tz.tz_dsttime = 7;
	printf("time_now %d", time_now(&now, &tz));
	printf(" %ld %ld %d %d\n", (long) now.tv_sec, (long) now.tv_usec, tz.tz_minuteswest, tz.tz_dsttime);

	for (z = 0; z < ARRAY_SIZE(zones); z++) {
		setenv("TZ", zones[z], 1);
		tzset();
		for (i = 0; i < ARRAY_SIZE(secs); i++) {
			h_reset();
			for (j = 0; j < ARRAY_SIZE(tzs); j++)
			for (k = 0; k < ARRAY_SIZE(dates); k++)
			for (local = 0; local < 2; local++)
			for (l = 0; l < ARRAY_SIZE(customs); l++) {
				struct time time = { secs[i], tzs[j] };
				const char *text = str(mkdate(&time, dates[k], local, customs[l]));

				h_str(text);
				if (verbose)
					printf("date %s %ld %d %d %d %zu [%s]\n", zones[z], (long) secs[i], tzs[j], dates[k], local, l, text);
			}
			printf("date %s %ld %016llx\n", zones[z], (long) secs[i], (unsigned long long) fnv);
		}

		for (n = 0; n < 40000; n++) {
			struct time time;
			unsigned kind = rnd_n(4);

			if (kind == 0)
				time.sec = rnd() >> 31;
			else if (kind == 1)
				time.sec = (time_t) (rnd() >> 24) - ((time_t) 1 << 39);
			else
				time.sec = 1500000000 - (time_t) (rnd() >> rnd_n(40) >> 24) + rnd_n(100000);
			time.tz = ((int) rnd_n(105) - 48) * 900;

			h_reset();
			h_str(mkdate(&time, DATE_DEFAULT, false, NULL));
			h_str(mkdate(&time, DATE_DEFAULT, true, NULL));
			h_str(mkdate(&time, DATE_RELATIVE, false, NULL));
			h_str(mkdate(&time, DATE_RELATIVE_COMPACT, true, NULL));
			h_str(mkdate(&time, DATE_CUSTOM, false, "%Y-%m-%dT%H:%M:%S%z"));
			h_case("date-random", n, 1000);
		}
	}
	{
		struct time time = { 1500000000, -7200 };

		printf("date-default [%s]", mkdate(&time, DATE_DEFAULT, false, NULL));
		printf(" [%s]", mkdate(&time, DATE_DEFAULT, true, NULL));
		printf(" [%s]", mkdate(&time, DATE_CUSTOM, false, "%a %d %b %Y %z"));
		time.sec -= 86400 * 3;
		printf(" [%s]", mkdate(&time, DATE_RELATIVE, false, NULL));
		printf(" [%s]", mkdate(&time, DATE_RELATIVE_COMPACT, false, NULL));
		time.sec += 86400 * 30;
		printf(" [%s]", mkdate(&time, DATE_RELATIVE, false, NULL));
		printf(" [%s]", mkdate(&time, DATE_RELATIVE_COMPACT, false, NULL));
		printf(" [%s]", str(mkdate(NULL, DATE_DEFAULT, false, NULL)));
		time.sec = 0;
		printf(" [%s]\n", str(mkdate(&time, DATE_DEFAULT, false, NULL)));
	}

	printf("status-message [%s]", get_status_message(SUCCESS));
	printf(" %d [%s]", error("Error %d: %s", 42, "text"), get_status_message(ERROR_CUSTOM_MESSAGE));
	printf(" [%s]", get_status_message(SUCCESS));
	printf(" %d", success("Fine %s", "indeed"));
	printf(" [%s]", get_status_message(SUCCESS));
	printf(" [%s]", get_status_message(SUCCESS));
	printf(" [%s] [%s]\n", get_status_message(ERROR_OUT_OF_MEMORY), get_status_message(ERROR_UNMATCHED_QUOTATION));
	printf("digits %d %d %d %d %d %d %d\n", count_digits(0), count_digits(9), count_digits(10),
	       count_digits(123456789012UL), apply_step(0.5, 10), apply_step(3.7, 10), apply_step(0.01, 10));
}

int
main(int argc, const char *argv[])
{
	static const char *files[] = {
		"main/emoji-test", "blob/wrap-lines-test", "tigrc/truncation-test", "log/pretty-format-test",
		"graph/20-tig-all-long-test", "tigrc/parse-test", "tigrc/view-column-test", "graph/15-many-merges-test",
	};
	size_t i;

	if (argc < 2)
		die("usage: cdriver /path/to/tig/test");
	verbose = getenv("DIFF_VERBOSE") != NULL;

	test_codepoints();
	for (i = 0; i < ARRAY_SIZE(files); i++)
		test_utf8_file(argv[1], files[i]);
	test_utf8_random();
	test_string();
	test_types();
	test_map();
	test_parse();
	test_util();
	return 0;
}
