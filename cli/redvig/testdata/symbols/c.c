/* What the query of a language must find; c.txt is the result. */
#include <linux/list.h>
#include "local.h"

#define LIMIT 10
#define MAX(a, b) \
	((a) > (b) ? (a) : (b))

struct node;
typedef struct { int width; } size_type, *size_ptr;
typedef int (*handler)(struct node *n);

enum color { RED, GREEN = LIMIT };

struct node {
	struct node *next;
	int a, b[LIMIT], flags : 3;
	int (*open)(struct node *n, int mode);
	union { long number; char *text; };
};

extern int total;
static int count, *place = &total;
int add(int a, int b);
static const struct node first = {
	.open = node_open,
	.a = MAX(1, 2),
};

static int __init node_open(struct node *n, int mode)
{
	int total = mode;
	struct node *n2 = n->next, copy;

	for (int i = 0; i < LIMIT; i++)
		total += add(i, count);
	n2->open(n2, total);
	{
		int inner = sizeof(struct node);
		count = inner;
	}
	if (total)
		goto out;
out:
	return copy.a;
}

#ifdef CONFIG_SMP
SYSCALL_DEFINE2(node, int, a, int, b)
{
	int ret = add(a, b);
	return ret;
}
#endif

char *name(const char *(*get)(void), handler h) { return h ? get() : 0; }
