//! The D-Bus side: the names it uses, the exported agent, its
//! registration with obexd, and reading the pushed file.

pub(crate) mod agent;
pub(crate) mod interface;
pub(crate) mod register;
pub(crate) mod transfer;
