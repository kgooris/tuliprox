//! Filters are changed in one place, the Templates screen. This leads there from a target, and back.

use super::filter_wizard::FilterRequest;
use std::{cell::RefCell, rc::Rc};
use yew::prelude::*;

type Question = Rc<RefCell<Box<dyn Fn() -> bool>>>;

#[derive(Clone)]
pub struct FilterJump {
    /// what the Templates screen has to open; the number makes two equal requests differ
    pub request: Option<(u32, FilterRequest)>,
    pub open: Callback<FilterRequest>,
    pub back: Callback<()>,
    /// asks the Sources screen whether it has unsaved changes
    pub unsaved_sources: Question,
}

impl PartialEq for FilterJump {
    fn eq(&self, other: &Self) -> bool { self.request == other.request }
}

pub fn no_question() -> Question { Rc::new(RefCell::new(Box::new(|| false))) }
