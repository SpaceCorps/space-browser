//! Independent process foundation for explicitly trusted local fixtures. No hostile-site execution.
mod broker;
mod containment;
pub mod protocol;
pub mod worker;
pub use broker::{Budgets, Cancellation, Error, Fixture, Policy, Renderer};

mod interactive;
pub use interactive::{InteractiveRenderer, PaintStamp};
