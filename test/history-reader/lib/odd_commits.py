"""Commits with everything git tolerates in them, and some things that it does not."""

from objects import EMPTY_TREE, IDENT, commit

BASE = [commit(message=b"parent %d\n" % number, committer=b"C <c@example.net> %d +0000" % (999999000 + number))
        for number in range(1, 5)]
WHEN = b"1000000000 +0000"

IDENTITIES = {
    "ordinary": b"A U Thor <author@example.net> " + WHEN,
    "no-name": b"<author@example.net> " + WHEN,
    "only-space-as-name": b" <author@example.net> " + WHEN,
    "many-spaces-as-name": b"    <author@example.net> " + WHEN,
    "empty-email": b"A U Thor <> " + WHEN,
    "nothing-in-front-of-empty-email": b"<> " + WHEN,
    "empty": b"",
    "only-space": b" ",
    "no-email": b"A U Thor " + WHEN,
    "no-opening-bracket": b"A U Thor author@example.net> " + WHEN,
    "no-closing-bracket": b"A U Thor <author@example.net " + WHEN,
    "brackets-reversed": b"A >author@example.net< " + WHEN,
    "brackets-reversed-then-closed": b"A >author@example.net<> " + WHEN,
    "double-brackets": b"A U Thor <<author@example.net>> " + WHEN,
    "two-emails": b"A U Thor <author@example.net> <second@example.net> " + WHEN,
    "closing-bracket-in-email": b"A U Thor <author>x@example.net> " + WHEN,
    "closing-bracket-in-name": b"A > U Thor <author@example.net> " + WHEN,
    "closing-bracket-after-date": b"A U Thor <author@example.net> 1000000000 +0000>",
    "closing-bracket-in-date": b"A U Thor <author@example.net> 1000> 2000 +0100",
    "spaces-in-email": b"A U Thor < author@example.net > " + WHEN,
    "no-space-before-email": b"A U Thor<author@example.net> " + WHEN,
    "no-space-after-email": b"A U Thor <author@example.net>" + WHEN,
    "spaces-around-name": b"  A U  Thor   <author@example.net>   " + WHEN,
    "tabs": b"\tA\tU Thor\t<author@example.net>\t1000000000\t+0000\t",
    "vertical-tab-and-form-feed": b"\x0bA U Thor\x0b\x0c<author@example.net>\x0b1000000000\x0c+0000",
    "vertical-tab-before-timezone": b"A U Thor <author@example.net> 1000000000\x0b+0100",
    "carriage-return": b"A U Thor\r<author@example.net>\r1000000000\r+0100\r",
    "quotes-and-dots": b"\"A. U. Thor\", <author@example.net.> " + WHEN,
    "utf-8": "René Lévesque 作者 <rené@example.ch> ".encode() + WHEN,
    "emoji": "👩‍💻 <a@example.net> ".encode() + WHEN,
    "latin-1-bytes": b"Ren\xe9 <ren\xe9@example.net> " + WHEN,
    "invalid-utf-8": b"A\xff\xfe\xc0\x80\xed\xa0\x80 <a\xf8@example.net> " + WHEN,
    "truncated-utf-8": "Ren\u00e9".encode()[:-1] + b"<a@example.net> " + WHEN,
    "no-break-space-around-name": "\u00a0A\u00a0 <a@example.net> ".encode() + WHEN,
    "control-characters": b"A\x01\x02\x03\x1b[31mB\x7f <a\x03@example.net> " + WHEN,
    "looks-like-a-record": b"A\x03commit > " + b"1" * 40 + b" <a@example.net> " + WHEN,
    "percent": b"%H %x00 %s <%aE@example.net> " + WHEN,
    "long-name": b"N" * 5000 + b" <a@example.net> " + WHEN,
    "very-long-name": b"N" * 200000 + b" <" + b"e" * 200000 + b"@example.net> " + WHEN,
}

DATES = {
    "none": b"", "only-space": b" ", "no-timezone": b" 1000000000", "no-timezone-but-space": b" 1000000000 ",
    "zero": b" 0 +0000", "one": b" 1 +0000", "leading-zeros": b" 0000000001000000000 +0000",
    "signed": b" +1000000000 +0000", "negative": b" -1 +0000", "very-negative": b" -1000000000 +0100",
    "hexadecimal": b" 0x3b9aca00 +0000", "fraction": b" 1000000000.5 +0000", "exponent": b" 1e9 +0000",
    "words": b" Sun Sep 9 01:46:40 2001 +0000", "iso": b" 2001-09-09 01:46:40 +0000", "letter-before": b" x1000000000 +0000",
    "letter-after": b" 1000000000x +0000", "garbage-after": b" 1000000000 +0100 garbage", "digits-after": b" 1000000000 +0100 +0200",
    "no-space-before-timezone": b" 1000000000+0100", "many-spaces": b"   1000000000    +0100   ",
    "2^31-1": b" 2147483647 +0000", "2^31": b" 2147483648 +0000", "2^32-1": b" 4294967295 +0000", "2^32": b" 4294967296 +0000",
    "2^34-1": b" 17179869183 +0000", "2^34": b" 17179869184 +0000", "2^40": b" 1099511627776 +0000",
    "2^53+1": b" 9007199254740993 +0000", "2^63-1": b" 9223372036854775807 +0100", "2^63": b" 9223372036854775808 +0100",
    "2^64-2": b" 18446744073709551614 +0100", "2^64-1": b" 18446744073709551615 +0100", "2^64": b" 18446744073709551616 +0100",
    "30-digits": b" 123456789012345678901234567890 +0100", "300-digits": b" " + b"9" * 300 + b" +0100",
}
for zone in ("-0000", "+0530", "-0330", "+1400", "-1200", "+0099", "+2400", "+9999", "-9999", "+10000", "+99999", "+0", "-0", "+1",
             "-5", "+05", "-005", "+00000100", "+000000000000000000000100", "+2147483646", "+2147483647", "+2147483648", "-2147483647",
             "-2147483648", "-2147483649", "+9223372036854775807", "+9223372036854775808", "-9223372036854775809",
             "+99999999999999999999", "0100", "+", "-", "+-100", "--100", "++100", "+05:30", "+01x", "UTC", "Z", "- 100", "+ 0100"):
    DATES["timezone " + zone] = b" 1000000000 " + zone.encode()

MESSAGES = {
    "empty": b"", "one-newline": b"\n", "only-newlines": b"\n\n\n\n", "only-spaces": b"   \n  \n",
    "no-newline-at-end": b"subject", "ordinary": b"subject\n\nbody\n", "no-blank-line-before-body": b"subject\nbody\nmore\n",
    "several-lines-then-body": b"one\ntwo\nthree\n\nbody\n", "blank-lines-first": b"\n\n\nsubject\n",
    "blank-lines-with-spaces-first": b"  \n\t\n \t \nsubject\n", "spaces-around": b"   subject   \n\nbody\n",
    "spaces-around-several-lines": b"  one  \n  two\t\n\tthree \n\nbody\n", "line-with-spaces-ends-subject": b"one\n   \ntwo\n",
    "line-with-tab-ends-subject": b"one\n\t\ntwo\n", "carriage-returns": b"one\r\ntwo\r\n\r\nbody\r\n", "only-carriage-returns": b"one\rtwo\r\rthree",
    "carriage-return-in-the-middle": b"one\r two\n", "vertical-tab-line": b"one\n\x0b\ntwo\n\nbody\n", "form-feed-line": b"one\n\x0c\ntwo\n\nbody\n",
    "vertical-tab-at-end": b"one\x0b\ntwo\x0c\n\nbody\n", "vertical-tab-first": b"\x0b\none\n", "tabs": b"\tone\ttwo\t\n",
    "no-break-space": "\u00a0one\u00a0\n\u00a0\ntwo\n".encode(), "ideographic-space": "\u3000one\u3000\n\u3000\n".encode(),
    "next-line-character": "one\u0085two\u2028three\u2029four\n".encode(), "utf-8": "René 作者 👩‍💻 e\u0301\n".encode(),
    "byte-order-mark": b"\xef\xbb\xbfsubject\n", "invalid-utf-8": b"\xff\xfe\xc3(\xe2\x82 \xf0\x9f\n", "overlong-utf-8": b"\xc0\xaf \xe0\x80\xaf\n",
    "surrogates": b"\xed\xa0\x80\xed\xb0\x80\n", "all-bytes": bytes(range(1, 256)) + b"\n", "end-of-text": b"a\x03b\x03\n",
    "end-of-text-and-newline": b"a\x03\ncommit > " + b"2" * 40 + b" \n", "only-end-of-text": b"\x03\n", "escape-codes": b"\x1b[31mred\x1b[m \x9b1m\n",
    "percent": b"%H%n%x00%%s\n", "comment-line": b"# comment\nsubject\n", "scissors": b"# ---- >8 ----\n",
    "patch-prefix": b"[PATCH 1/2] subject\n", "headers-as-text": b"author X <x@example.net> 1 +0100\nencoding ISO-8859-1\n",
    "looks-like-headers-after-blank": b"\nauthor X <x@example.net> 1 +0100\n", "trailers": b"subject\n\nSigned-off-by: X <x@example.net>\n",
    "nul-in-subject": b"one\0two\n", "nul-first": b"\0one\n", "nul-after-newline": b"one\n\0two\n", "nul-in-body": b"one\n\nbo\0dy\n",
    "nul-in-second-line": b"one\ntw\0o\nthree\n", "nul-at-end": b"one\n\0", "many-nuls": b"\0" * 5000,
    "long-line": b"x" * 5000 + b"\n", "long-line-at-power-of-two": b"x" * 65536, "long-line-with-spaces-at-end": b"x" * 4095 + b" " * 5000 + b"\ny\n",
    "very-long-line": b"0123456789abcdef" * 200000 + b"\n", "very-many-lines": b"word\n" * 200000, "very-many-blank-lines": b"\n" * 300000 + b"subject\n",
    "very-long-body": b"subject\n\n" + b"body of the message\n" * 200000,
}

SIGNATURE = b"gpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEzBAABCAAdFiEE\n =abcd\n -----END PGP SIGNATURE-----\n"
MERGETAG = (b"mergetag object " + b"1" * 40 + b"\n type commit\n tag v1\n tagger T <t@example.net> 1 +0000\n \n author X <x@example.net> 1 +0000\n"
            b" encoding ISO-8859-1\n")
HEADERS = {
    "signature": SIGNATURE, "sha-256-signature": SIGNATURE.replace(b"gpgsig", b"gpgsig-sha256"),
    "ssh-signature": b"gpgsig -----BEGIN SSH SIGNATURE-----\n U1NIU0lH\n -----END SSH SIGNATURE-----\n",
    "mergetag": MERGETAG, "several-mergetags": MERGETAG * 3 + SIGNATURE, "unknown": b"HG:extra rebase_source:0123\nxyz\n", "no-value": b"foo\nbar \n",
    "encoding-in-continuation": b"gpgsig x\n encoding ISO-8859-1\n", "author-in-continuation": b"foo x\n author X <x@example.net> 1 +0000\n",
    "second-author": b"author Second <second@example.net> 5 +0100\n", "second-committer": b"committer Second <second@example.net> 5 +0100\n",
    "second-author-without-email": b"author Second\n", "second-author-empty": b"author \n", "author-without-space": b"author\n",
    "author-with-tab": b"author\tX <x@example.net> 1 +0000\n", "author-in-capitals": b"Author X <x@example.net> 1 +0000\n",
    "longer-name": b"authorship X <x@example.net> 1 +0000\ncommitters X <x@example.net> 1 +0000\n",
    "late-parent": b"parent " + b"1" * 40 + b"\n", "late-tree": b"tree " + b"1" * 40 + b"\n", "nul": b"foo b\0ar\nauthor X <x@example.net> 1 +0000\n",
    "nul-first": b"\0foo\n", "line-with-space": b" \n", "line-with-tab": b"\t\n", "carriage-return": b"\r\n", "very-long": b"foo " + b"x" * 300000 + b"\n",
    "very-many": b"foo bar\n" * 20000,
}

ENCODINGS = [
    "UTF-8", "utf-8", "UTF8", "utf8", "Utf-8", "UTF_8", "utf--8", "UTF-8 ", " UTF-8", "\"UTF-8\"", "UTF-8//IGNORE", "UTF-8-MAC", "", " ", "x",
    "no-such-encoding", "ISO-8859-1", "iso-8859-1", "ISO8859-1", "iso88591", "latin1", "latin-1", "LATIN-1", "Latin1", "l1", "ISO-8859-1 ",
    "ISO-8859-1//TRANSLIT", "ISO-8859-2", "ISO-8859-15", "CP1252", "windows-1252", "WINDOWS-1251", "CP437", "KOI8-R", "KOI8-U", "US-ASCII",
    "ASCII", "ANSI_X3.4-1968", "646", "SHIFT_JIS", "SJIS", "CP932", "EUC-JP", "ISO-2022-JP", "GB18030", "GB2312", "GBK", "BIG5",
    "EUC-KR", "UTF-7", "UTF-16", "UTF-16LE", "UTF-16BE", "UTF-16LE-BOM", "UTF-16BE-BOM", "UTF-32", "UCS-2", "UCS-4", "IBM037", "MACINTOSH",
]
TEXTS = {
    "ascii": b"plain subject\nsecond ~ line \\\n", "latin-1": "Ren\u00e9 \u00a3 \u00ff\n".encode("latin-1"), "utf-8": "René 作者\n".encode(),
    "cyrillic": "Привет мир\n".encode("koi8-r"), "japanese-euc": "日本語の件名\n".encode("euc-jp"), "japanese-sjis": "日本語表ソ\n".encode("shift-jis"),
    "japanese-iso-2022": "日本語\n".encode("iso-2022-jp"), "chinese": "中文標題\n".encode("gb18030"), "truncated": "日本語".encode("euc-jp")[:-1],
    "windows-only": b"\x80\x93quoted\x94 \x81\x8d\n", "no-break-space-line": b"one\n\xa0\ntwo\n",
}


NOT_LIKE_ASCII = {"UTF-16": "utf-16", "UTF-16LE": "utf-16-le", "UTF-16BE": "utf-16-be", "UTF-16LE-BOM": "utf-16", "UTF-32": "utf-32",
                  "UCS-2": "utf-16-le", "UCS-4": "utf-32-be", "IBM037": "cp037"}


def as_utf_8(text, encoding):
    """What git makes of `text` as far as line breaks and NUL are concerned."""
    if encoding == "UCS-4" and len(text) % 4 == 0:
        return b"one line, as iconv also accepts numbers that are no characters"
    try:
        return text.decode(NOT_LIKE_ASCII[encoding]).encode()
    except (KeyError, UnicodeError):
        return text


def prints_undefined(content):
    """Whether git reads memory behind the commit to print it, as it does after a header that a NUL or
    the end of the commit cuts off, so that it can print something else each time."""
    headers = content.partition(b"\0")[0].partition(b"\n\n")[0]
    text = content
    if b"\nencoding " in headers:
        encoding = headers.partition(b"\nencoding ")[2].partition(b"\n")[0].decode()
        text = as_utf_8(content.partition(b"\0")[0], encoding).partition(b"\0")[0]
    position = 0
    while position < len(text) and text[position] != 0:
        ends = [end for end in (text.find(b"\n", position), text.find(b"\0", position)) if end >= 0]
        end = min(ends, default=len(text))
        if end == position:
            return False
        position = end + 1
    return position > len(text)


def raw(tree=b"tree " + EMPTY_TREE.encode() + b"\n", rest=b"author " + IDENT + b"\ncommitter " + IDENT + b"\n\nsubject\n"):
    return tree + rest


def broken_structures(parents):
    first, second = parents[0].encode(), parents[1].encode()
    end = b"author " + IDENT + b"\ncommitter " + IDENT + b"\n\nsubject\n"
    many = b"".join(b"parent %s\n" % parent.encode() for parent in parents)
    return {
        "no-author": raw(rest=b"committer " + IDENT + b"\n\nsubject\n"), "no-committer": raw(rest=b"author " + IDENT + b"\n\nsubject\n"),
        "neither-author-nor-committer": raw(rest=b"\nsubject\n"), "nothing-after-tree": raw(rest=b""), "only-newline-after-tree": raw(rest=b"\n"),
        "committer-first": raw(rest=b"committer X <x@example.net> 1 +0100\nauthor " + IDENT + b"\n\nsubject\n"),
        "no-blank-line": raw(rest=b"author " + IDENT + b"\ncommitter " + IDENT + b"\n"),
        "ends-in-committer": raw(rest=b"author " + IDENT + b"\ncommitter " + IDENT), "ends-in-author": raw(rest=b"author A <a@exam"),
        "header-between": raw(rest=b"author " + IDENT + b"\nfoo bar\ncommitter " + IDENT + b"\n\nsubject\n"),
        "header-before-author": raw(rest=b"encoding ISO-8859-1\nauthor Ren\xe9 <a@example.net> 1 +0000\ncommitter " + IDENT + b"\n\nR\xe9\n"),
        "text-instead-of-headers": raw(rest=b"hello\nworld\n\nsubject\n"), "blank-line-after-tree": raw(rest=b"\n" + end),
        "nul-in-author": raw(rest=b"author A\0B <a@example.net> 1 +0000\ncommitter " + IDENT + b"\n\nsubject\n"),
        "nul-in-committer": raw(rest=b"author " + IDENT + b"\ncommitter C <c@example.net> 1 +00\x0000\n\nsubject\n"),
        "nul-instead-of-headers": raw(rest=b"\0" + end), "nul-after-headers": raw(rest=end.replace(b"\n\n", b"\n\0\n")),
        "unknown-tree": raw(b"tree " + b"1" * 40 + b"\n"), "null-tree": raw(b"tree " + b"0" * 40 + b"\n"), "tree-in-capitals": raw(b"tree " + EMPTY_TREE.upper().encode() + b"\n"),
        "commit-as-tree": raw(b"tree " + first + b"\n"), "no-tree": raw(b""), "empty": b"", "short-tree": raw(b"tree 1234\n"), "tree-not-hexadecimal": raw(b"tree " + b"x" * 40 + b"\n"),
        "long-tree": raw(b"tree " + b"1" * 64 + b"\n"), "tree-twice": raw(b"tree " + b"1" * 40 + b"\n" + b"tree " + b"2" * 40 + b"\n"), "tree-with-carriage-return": raw(b"tree " + b"1" * 40 + b"\r\n"),
        "only-tree-without-newline": b"tree " + b"1" * 40, "random-bytes": bytes(range(256)) * 4,
        "same-parent-twice": raw(rest=b"parent %s\nparent %s\n" % (first, first) + end), "same-parent-around-another": raw(rest=b"parent %s\nparent %s\nparent %s\n" % (first, second, first) + end),
        "parent-in-capitals": raw(rest=b"parent " + first.upper() + b"\n" + end), "parent-after-author": raw(rest=b"author " + IDENT + b"\nparent " + first + b"\ncommitter " + IDENT + b"\n\nx\n"),
        "parent-between-headers": raw(rest=b"parent " + first + b"\nfoo bar\nparent " + second + b"\n" + end), "all-parents": raw(rest=many + end),
        "parent-missing": raw(rest=b"parent " + b"3" * 40 + b"\n" + end), "second-parent-missing": raw(rest=b"parent " + first + b"\nparent " + b"3" * 40 + b"\n" + end),
        "null-parent": raw(rest=b"parent " + b"0" * 40 + b"\n" + end), "short-parent": raw(rest=b"parent 1234\n" + end), "abbreviated-parent-with-spaces": raw(rest=b"parent " + first[:20] + b" " * 20 + b"\n" + end),
        "parent-not-hexadecimal": raw(rest=b"parent " + b"g" * 40 + b"\n" + end), "parent-with-two-spaces": raw(rest=b"parent  " + first + b"\n" + end),
        "parent-with-space-after": raw(rest=b"parent " + first + b" \n" + end), "parent-with-carriage-return": raw(rest=b"parent " + first + b"\r\n" + end),
        "parent-at-end": raw(rest=b"parent " + first + b"\n"), "parent-at-end-without-newline": raw(rest=b"parent " + first), "parent-is-the-tree": raw(rest=b"parent " + EMPTY_TREE.encode() + b"\n" + end),
        "parent-and-little-else": raw(rest=b"parent " + first + b"\n\n"), "parent-and-nothing-from-author": raw(rest=b"parent " + first + b"\nauthor"),
    }


def odd_commits(parents):
    """All odd commits by name; those without a structure of their own have one of `parents`."""
    found = {}
    one = parents[:1]
    for name, ident in IDENTITIES.items():
        found["author/" + name] = commit(one, author=ident)
        found["committer/" + name] = commit(one, committer=ident)
    for name, date in DATES.items():
        found["author-date/" + name] = commit(one, author=b"A U Thor <author@example.net>" + date)
        found["committer-date/" + name] = commit(one, committer=b"A U Thor <author@example.net>" + date)
    for name, message in MESSAGES.items():
        found["message/" + name] = commit(one, message=message)
    for name, header in HEADERS.items():
        found["header/" + name] = commit(one, headers=header)
        found["header-and-text/" + name] = commit(one, headers=header + b"encoding ISO-8859-1\n", message=b"\xe9\n", author=b"\xe9 <a@example.net> 1 +0100")
    for encoding in ENCODINGS:
        header = b"encoding " + encoding.encode() + b"\n"
        for name, text in TEXTS.items():
            words = text.split(b"\n")[0]
            found[f"encoding/{encoding}/{name}"] = commit(one, author=words + b" <a@example.net> 1000000000 +0100", headers=header, message=text)
        found[f"encoding/{encoding}/nul"] = commit(one, headers=header, message=b"caf\xe9\0x\n")
        found[f"encoding/{encoding}/after-signature"] = commit(one, headers=SIGNATURE + header, message=b"caf\xe9\n")
    latin = commit(one, author=b"Ren\xe9 <a@example.net> 1 +0100", message=b"caf\xe9\n", headers=b"encoding ISO-8859-1\nencoding KOI8-R\n")
    found["encoding/two-headers"] = latin
    found["encoding/two-headers-reversed"] = latin.replace(b"ISO-8859-1\nencoding KOI8-R", b"KOI8-R\nencoding ISO-8859-1")
    found["encoding/none"] = commit(one, author=b"Ren\xe9 <a@example.net> 1 +0100", message=b"caf\xe9\n")
    found["encoding/no-value"] = commit(one, headers=b"encoding\n", message=b"caf\xe9\n")
    found["encoding/tab"] = commit(one, headers=b"encoding\tISO-8859-1\n", message=b"caf\xe9\n")
    found["encoding/carriage-return"] = commit(one, headers=b"encoding ISO-8859-1\r\n", message=b"caf\xe9\n")
    found["encoding/in-capitals"] = commit(one, headers=b"ENCODING ISO-8859-1\n", message=b"caf\xe9\n")
    found["encoding/utf-16-text"] = commit(one, headers=b"encoding UTF-16LE\n", message="subject\n".encode("utf-16le"))
    found["encoding/latin-1-white-space"] = commit(one, author=b"\xa0A\xa0 <a@example.net> 1 +0100", headers=b"encoding ISO-8859-1\n", message=b"\x85\n\xa0x\xa0\n\x85\ny\n")
    for name, content in broken_structures(parents).items():
        found["structure/" + name] = content
    return found
