//! The D-Bus side: the names it uses, the exported agent, its
//! registration with obexd, reading the pushed file, and naming the
//! device that sends it.

pub(crate) mod agent;
pub(crate) mod device;
pub(crate) mod interface;
pub(crate) mod register;
pub(crate) mod transfer;
