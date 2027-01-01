//! All tests of this crate that see it from outside, in one program: each program of its own would
//! link every library again, which takes longer than running most of them.

mod clients;
mod server;
