//! One Foresheet for all files (docs/plan.md, section 4). The command `foresheet FILE` only asks: the program that has the windows
//! listens on a socket, and is started if there is none.
//!
//! What they say to each other, in this order:
//!
//! 1. The command: what it wants ([`Ask`]).
//! 2. The program's window thread: that it is there. A thread of the socket alone would say so for a frozen window.
//! 3. The command: go on. One that has lost its patience never says it, so no file is opened twice.
//! 4. The program: that the files are open, or why not.
//! 5. If the command waits: that the last of them was closed.

mod client;
mod message;
mod place;
mod server;
mod target;

pub use client::{Asked, NoAnswer, ask, hand};
pub use message::{Ask, NotAnAsk};
pub use place::{Claim, Home, NoHome, leave_session};
pub use server::{Knock, Reply, serve};
pub use target::{Place, Target};
