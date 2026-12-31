//! Count only incoming notes in the loaded view. An explicit choice marks
//! that set, even when a newer page exists elsewhere.
use agentciv_board::{
    marks::{Mark, Window},
    screen::model::{BoardView, ViewPost},
    state::{Post, State},
};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Seen {
    window: Window,
    counts: BTreeMap<String, usize>,
    partial: bool,
}

impl Seen {
    pub fn load<'a>(
        state: &State,
        posts: impl Iterator<Item = &'a Post>,
        complete: bool,
        gap: bool,
    ) -> Self {
        let mut window = Window::inspect(state, posts, complete);
        window.gap |= gap;
        Self {
            window,
            partial: !complete,
            ..Default::default()
        }
    }

    pub fn apply(&mut self, post: &mut ViewPost) {
        let mark = &self.window.notes[&post.id];
        post.area = mark.conversation().to_owned();
        post.unread =
            !self.window.unavailable && !post.own && post.withheld.is_none() && mark.is_new();
        if post.unread {
            *self.counts.entry(post.area.clone()).or_default() += 1;
        }
    }

    pub fn notice(&self) -> &'static str {
        if self.window.unavailable {
            "Local marks unavailable. No counts shown."
        } else if self.window.gap {
            "History changed or may have gaps. Counts are unavailable. Review the visible notes."
        } else if self.partial {
            "Only this page is counted. Other pages or dates may have new notes."
        } else {
            "New means incoming notes you have not marked here. Marks stay on this device."
        }
    }

    pub fn reliable(&self) -> bool {
        !self.window.unavailable && !self.window.gap
    }

    pub fn label(&self, area: &str) -> String {
        if self.window.gap || self.window.unavailable {
            return String::new();
        }
        match self.counts.get(area) {
            Some(n) if self.partial => format!("   {n} unmarked on page"),
            Some(n) => format!("   {n} new"),
            None => String::new(),
        }
    }

    pub fn divider(&self) -> &'static str {
        if self.window.gap || self.partial {
            "Unmarked on this page"
        } else {
            "New since your local mark"
        }
    }

    pub fn can_mark(&self, area: &str) -> bool {
        self.counts.contains_key(area)
    }

    pub fn select(&self, view: &BoardView, area: &str) -> Vec<Mark> {
        view.posts
            .iter()
            .filter(|post| post.area == area && post.unread)
            .filter_map(|post| self.window.notes.get(&post.id).cloned())
            .collect()
    }

    pub fn marked(&mut self, view: &mut BoardView, area: &str) {
        self.counts.remove(area);
        for post in view.posts.iter_mut().filter(|p| p.area == area) {
            post.unread = false;
        }
    }
}
