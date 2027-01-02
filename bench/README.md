# Benchmarks

`sh bench/run.sh` builds each program in PPL and in C, checks that both give the same result, and prints their best times.
`PPLC` names the compiler, `pplc` by default, and `CC` the C compiler, `cc` by default. It needs a quiet computer: other
programs make the times longer.

- **`lz`:** the inner loop of a fast compressor on 8 MB: a table with the last place of each four bytes, matches against
  what came before, and how often each literal and length is there. It is mostly reads of `bytes`, and reads and writes of
  arrays whose length the type gives.

On one computer PPL took 79 milliseconds and C 61. Without the tests of bounds and overflow, PPL would have taken 72.5.
