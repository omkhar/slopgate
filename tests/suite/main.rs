//! Evals for the gate: it must stop each class of slop and pass ordinary work.
//!
//! The classes of slop are in `gate::slop` and the ordinary work is in
//! `gate::clean`. The other tests pin one rule each: what is read, how a
//! manifest is parsed, how the base and the trailers are found. A rule that no
//! test pins is a rule to delete.

mod audit;
mod common;
mod gate;
mod manifests;
mod measure;
mod pipeline;
