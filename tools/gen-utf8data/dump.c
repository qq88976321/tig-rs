/* Dump the per code point properties tig's string.c needs from the bundled utf8proc:
 * "<charwidth> <is category Lu>" for U+0000..U+10FFFF, one line per code point.
 *
 * Build and run (see gen.py):
 *   cc -I$TIG -o dump dump.c $TIG/compat/utf8proc.c && ./dump > props.txt
 */
#include <stdio.h>
#include "compat/utf8proc.h"

int
main(void)
{
	int c;

	for (c = 0; c < 0x110000; c++) {
		const utf8proc_property_t *p = utf8proc_get_property(c);

		printf("%d %d\n", utf8proc_charwidth(c), p->category == UTF8PROC_CATEGORY_LU);
	}
	/* Out of range code points map to utf8proc_properties[0]. */
	fprintf(stderr, "invalid: width %d, Lu %d\n", utf8proc_charwidth(-1),
		utf8proc_get_property(-1)->category == UTF8PROC_CATEGORY_LU);
	return 0;
}
