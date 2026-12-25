/* Extended test-graph: tgx v1|v2 ascii|utf8|chtype|colors  (differential test driver) */
#include "tig/tig.h"
#include "tig/util.h"
#include "tig/io.h"
#include "tig/graph.h"

struct commit {
	char id[SIZEOF_REV];
	struct graph_canvas canvas;
};

static int mode;
static struct graph *g;

static bool
print_symbol(void *__, const struct graph *graph, const struct graph_symbol *symbol, int color_id, bool first)
{
	if (mode == 0) {
		printf("%s", graph->symbol_to_ascii(symbol) + !!first);
	} else if (mode == 1) {
		printf("%s", graph->symbol_to_utf8(symbol) + !!first);
	} else if (mode == 2) {
		const chtype *c = graph->symbol_to_chtype(symbol);
		if (!first) printf("%x,", (unsigned) c[0]);
		printf("%x ", (unsigned) c[1]);
	} else {
		printf("%c", color_id < 0 ? '*' : 'a' + color_id);
	}
	return false;
}

static void
print_commit(struct graph *graph, struct commit *commit, const char *title)
{
	graph->foreach_symbol(graph, &commit->canvas, print_symbol, NULL);
	if (commit->canvas.size)
		printf(" %d", graph->is_merge(&commit->canvas));
	printf(" %s\n", title);
}

int
main(int argc, const char *argv[])
{
	struct graph *graph;
	struct io io = {0};
	struct buffer buf;
	struct commit *commit = NULL;
	bool is_boundary;
	int i;

	if (argc < 3) die("usage");
	if (!(graph = init_graph(!strcmp(argv[1], "v1") ? GRAPH_DISPLAY_V1 : GRAPH_DISPLAY_V2)))
		die("Failed to allocate graph");
	mode = !strcmp(argv[2], "ascii") ? 0 : !strcmp(argv[2], "utf8") ? 1 : !strcmp(argv[2], "chtype") ? 2 : 3;
	for (i = 0; i < 128; i++)
		acs_map[i] = i | A_ALTCHARSET;

	if (!io_open(&io, "%s", ""))
		die("IO");

	while (!io_eof(&io)) {
		for (; io_get(&io, &buf, '\n', true); ) {
			char *line = buf.data;

			if (!prefixcmp(line, "commit ")) {
				line += STRING_SIZE("commit ");
				is_boundary = *line == '-';

				if (is_boundary)
					line++;

				commit = calloc(1, sizeof(*commit));
				if (!commit)
					die("Commit");
				string_copy_rev(commit->id, line);
				graph->add_commit(graph, &commit->canvas, commit->id, line, is_boundary);
				graph->render_parents(graph, &commit->canvas);

				if ((line = io_memchr(&buf, line, 0))) {
					print_commit(graph, commit, line);
					commit = NULL;
				}

			} else if (!prefixcmp(line, "parent ")) {
				/* like main.c: extra parents are ignored once add_commit saw some */
				graph->add_parent(graph, line + STRING_SIZE("parent "));

			} else if (!prefixcmp(line, "    ")) {

				if (!commit)
					continue;

				print_commit(graph, commit, line + 4);

				commit = NULL;
			}
		}
	}

	return 0;
}
