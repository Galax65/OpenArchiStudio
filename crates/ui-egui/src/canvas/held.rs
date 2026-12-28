//! A grip taken by a click: the button comes up and the grip stays in hand, following the pointer, until the next click puts it
//! down. A press held and moved is still a drag. What the grips' own code sees is one press, whenever the hand let go of the
//! button: the events between are kept from it (`BimApp::pace`), so every grip of every view works both ways.
use super::*;

/// How near a grip is taken, pixels: the reach the grips' own code has.
const REACH: f32 = 8.0;

#[derive(Default)]
pub(crate) struct Held {
    /// Where the grips that a press takes are on the screen, as the last frame had them.
    grips: RefCell<Vec<Pos2>>,
    hand: Hand,
    /// Whether this frame's release puts down what a click took, however soon after it.
    pub(super) put_down: bool,
}

#[derive(Clone, Copy, Default)]
enum Hand {
    #[default]
    Free,
    /// The button is down on a grip, which it took there.
    Pressed(Pos2),
    /// The button is up again, and what the window sees is that it is still down.
    Holding(Pos2),
}

impl Held {
    pub(super) fn note(&self, at: impl IntoIterator<Item = Pos2>) {
        self.grips.borrow_mut().extend(at);
    }
}

impl Canvas {
    /// The grips a press would take, by where they are: each view says so as it looks for one.
    pub(crate) fn note_grips(&self, at: impl IntoIterator<Item = Pos2>) {
        self.held.note(at);
    }

    /// A frame begins: the views name their grips again.
    pub(crate) fn forget_grips(&self) {
        self.held.grips.borrow_mut().clear();
    }

    /// Whether a grip taken by a click is in hand.
    #[cfg(test)]
    pub(crate) fn holding(&self) -> bool {
        matches!(self.held.hand, Hand::Holding(_))
    }

    /// A window's events, without those between the click that takes a grip and the click that puts it down. Escape and the
    /// secondary button put it back where it was.
    pub(crate) fn keep_in_hand(&mut self, events: &mut Vec<Event>) {
        self.held.put_down = false;
        let mut put_down = false;
        let grips = self.held.grips.borrow();
        if grips.is_empty() && matches!(self.held.hand, Hand::Free) {
            return;
        }
        let mut hand = self.held.hand;
        let release = |pos: Pos2| Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE };
        let mut out = Vec::with_capacity(events.len());
        for event in events.drain(..) {
            match (hand, &event) {
                (Hand::Free, &Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers })
                    if !modifiers.any() && grips.iter().any(|g| g.distance(pos) <= REACH) =>
                {
                    hand = Hand::Pressed(pos);
                }
                // Moved with the button down: a drag, which its release ends.
                (Hand::Pressed(from), Event::PointerMoved(at)) if at.distance(from) > STILL => hand = Hand::Free,
                (Hand::Pressed(from), &Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. }) => {
                    if pos.distance(from) <= STILL {
                        hand = Hand::Holding(from);
                        continue;
                    }
                    hand = Hand::Free;
                }
                (Hand::Holding(_), Event::PointerButton { button: PointerButton::Primary, pressed: true, .. }) => continue,
                (Hand::Holding(_), Event::PointerButton { button: PointerButton::Primary, pressed: false, .. }) => {
                    (hand, put_down) = (Hand::Free, true);
                }
                (
                    Hand::Holding(from),
                    Event::Key { key: Key::Escape, pressed: true, .. } | Event::PointerButton { button: PointerButton::Secondary, .. },
                ) => {
                    // Let go where it was taken, it changes nothing.
                    out.extend([Event::PointerMoved(from), release(from)]);
                    (hand, put_down) = (Hand::Free, true);
                    continue;
                }
                _ => {}
            }
            out.push(event);
        }
        drop(grips);
        (self.held.hand, self.held.put_down) = (hand, put_down);
        *events = out;
    }
}
