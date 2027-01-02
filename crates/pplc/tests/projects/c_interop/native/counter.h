/* A small C library for the C interop test (section 15.6). */
typedef struct counter counter;

int counter_open(int start, counter **out);
int counter_add(counter *c, int k);
int counter_get(const counter *c, int *value);
void counter_free(counter *c);
const char *counter_name(void);
int counter_sum(const char *s);
long long counter_live(void);
int counter_fill(char *buf, unsigned long size);
