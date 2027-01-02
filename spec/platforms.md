# PPL: what works where

This list changes with each release. A program that uses something where it is not there does not compile, and the message names it.

| | Linux | Windows | macOS | In a browser (ppljs) |
| --- | --- | --- | --- | --- |
| Programs for the console | yes | yes | not tested | |
| Windows (`std.ui`) | yes | yes | not tested | yes |
| Light threads (section 11.10) | x86-64 and arm64 | no, threads of the system | no | tasks |
| `std.net`, `std.tls`, `std.http` | yes | yes | not tested | `ppljs.md` |
| `std.sql.sqlite`, `std.sql.mysql`, `std.sql.pgsql` | yes | yes | not tested | no |
| `std.fs.notify` | reports by the system | reports by the system | compares files | no |
| `std.shm` | yes | yes, but `fd`, `read_only` and `seal` of a block | not yet | no |
| `std.os.unix` | yes | no | not yet | no |
| `std.os.linux` | yes | no | no | no |
| `std.os.windows` (empty) | no | yes | no | no |
| `std.net.ssh` | yes | only as an error | not tested | no |
| C libraries (`--lib`) and sites | yes | no | C libraries, not tested | no |
| `pplc … --profile` | programs | no | no | no |
| `int128`, `decimal` | yes | yes | not tested | `ppljs.md` |

- **The profiler** does not take C libraries and sites, nor `pplc run` and `pplc test`. It has no times for single lines, and none by the clock for a thread that waits.
- **`std.net.ssh`** goes through one login of OpenSSH (`ControlMaster`), which the OpenSSH of Windows does not have. A program that imports it can be made for Windows, and `ssh.connect` is an error there.
