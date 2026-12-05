//! The tabs, one of them in front, and one shown beside it when the screen
//! is split: the other pane is where a copy goes.

use crate::Pane;

#[derive(Debug)]
pub struct Desk {
    tabs: Vec<Pane>,
    front: usize,
    /// The tab shown beside the front one.
    beside: Option<usize>,
}

impl Desk {
    pub fn new(first: Pane) -> Desk {
        Desk {
            tabs: vec![first],
            front: 0,
            beside: None,
        }
    }

    pub fn tabs(&self) -> &[Pane] {
        &self.tabs
    }

    pub fn front(&self) -> &Pane {
        &self.tabs[self.front]
    }

    pub fn front_mut(&mut self) -> &mut Pane {
        &mut self.tabs[self.front]
    }

    pub fn front_index(&self) -> usize {
        self.front
    }

    /// Opens `pane` as a new tab in front; its index.
    pub fn open(&mut self, pane: Pane) -> usize {
        self.tabs.push(pane);
        self.front = self.tabs.len() - 1;
        self.front
    }

    pub fn switch(&mut self, index: usize) {
        if index < self.tabs.len() {
            if self.beside == Some(index) {
                self.beside = Some(self.front);
            }
            self.front = index;
        }
    }

    /// Closes a tab; the last one stays.
    pub fn close(&mut self, index: usize) {
        if self.tabs.len() < 2 || index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        let shift = |i: usize| if i > index { i - 1 } else { i };
        self.front = shift(self.front).min(self.tabs.len() - 1);
        self.beside = self
            .beside
            .filter(|&b| b != index)
            .map(shift)
            .filter(|&b| b != self.front);
    }

    /// Splits the screen: `other` shown beside the front tab. `None` joins it.
    pub fn split(&mut self, other: Option<usize>) {
        self.beside = other.filter(|&o| o < self.tabs.len() && o != self.front);
    }

    /// The pane beside the front one, when split.
    pub fn other(&self) -> Option<&Pane> {
        self.beside.map(|i| &self.tabs[i])
    }

    /// The index of the tab beside the front one, when split.
    pub fn beside(&self) -> Option<usize> {
        self.beside
    }

    pub fn other_mut(&mut self) -> Option<&mut Pane> {
        self.beside.map(|i| &mut self.tabs[i])
    }
}
