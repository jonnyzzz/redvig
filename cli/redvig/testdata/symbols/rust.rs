//! A sample.
use std::collections::{BTreeMap, HashMap as Map, hash_map::Entry};
use crate::store::{self, Store};
use super::base::*;
use serde;
use super::*;

pub const LIMIT: usize = 10;
static mut COUNT: u32 = LIMIT as u32;
pub type Items<'a> = Vec<&'a Item>;

#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    next: Option<Box<Item>>,
}
struct Id(u32);
union Bits { a: u32, b: f32 }

pub enum Color {
    Red,
    Named(String),
    Mixed { parts: Vec<Color> },
}

pub trait Priced: Named + store::Base {
    type Unit;
    const FREE: bool = false;
    fn price(&self, tax: u32) -> u32;
    fn label(&self) -> String { format!("{}", self.price(LIMIT)) }
}

impl Item {
    pub fn new(name: &str, (a, b): (u32, u32)) -> Result<Self, Error> {
        let mut total = a + b;
        for i in 0..LIMIT {
            total += i;
        }
        if let Some(next) = find(name) {
            return Ok(Item { name: next.name, next: None });
        }
        let add = |x: u32| x + total;
        match color {
            Color::Red | OTHER => store::open(add(1)),
            Color::Named(text) if text.is_empty() => Err(text)?,
            Color::Mixed { parts, .. } => parts.iter().map(Item::price).collect::<Vec<_>>(),
            other => other,
        }
    }
}

impl<T: Copy> Priced for List<T> {
    type Unit = T;
    fn price(&self, tax: u32) -> u32 { self.size(tax) }
}

macro_rules! shop {
    ($x:expr) => { $x };
}

mod inner {
    pub fn deep() { super::Item::new("", (1, 2)); shop!(LIMIT) }
}

fn broken( {
}

pub(crate) async fn last() -> impl Priced { todo!() }
