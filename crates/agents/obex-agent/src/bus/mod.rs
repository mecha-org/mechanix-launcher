//! The D-Bus side: the names it uses, the exported agent, its
//! registration with obexd, reading the pushed file, naming the device
//! that sends it, and following the file until it has arrived.

pub(crate) mod agent;
pub(crate) mod device;
pub(crate) mod interface;
pub(crate) mod received;
pub(crate) mod register;
pub(crate) mod transfer;
