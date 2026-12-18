//! Role-based access control for events.
//!
//! Membership is stored on the [`Event`](crate::Event) document itself as a
//! `uid -> role` map, so an event and who may touch it are always read and written
//! together — there is no second record to fall out of sync, and every membership
//! change goes through the same tracked write path as the event's own fields.
//!
//! [`Role`] itself lives in `steel_formats`, because a format's declared access policy is
//! written in these terms — a collection says "manager and above may write me" — and a
//! crate that could not name a role would have to describe its policy in some second
//! vocabulary that something else then translated.

pub use steel_formats::Role;
