/* Sums bytes; declared to PPL with no header of its own (extern c library
 * "bytesum.c"), so the compiler writes its prototype. */
#include <stdint.h>

int64_t bytesum(const uint8_t *data, int64_t n) {
    int64_t total = 0;
    for (int64_t i = 0; i < n; i++) total += data[i];
    return total;
}
