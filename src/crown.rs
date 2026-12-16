//! The travelling crown, SPEC section 8 "Results": the winner wears it on
//! the players and singing screens until someone else wins or the app
//! closes. Pure.
//!
//! A profile wears it wherever it sits. A guest has no identity, so a guest
//! wears it only in the slot that won, while that slot stays a guest.

use crate::store::records::{ProfileId, Seat};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Crown {
    /// Who won last: their slot and seat.
    winners: Vec<(usize, Seat)>,
}

impl Crown {
    /// A song ended with these winners. Nobody winning (all at 0 points,
    /// or scoring off) leaves the crown where it is.
    pub fn won(&mut self, winners: Vec<(usize, Seat)>) {
        if !winners.is_empty() {
            self.winners = winners;
        }
    }

    /// Whether whoever sits in `slot` as `seat` wears it.
    pub fn wears(&self, slot: usize, seat: Seat) -> bool {
        match seat {
            Seat::Profile(id) => self.winners.iter().any(|(_, s)| *s == Seat::Profile(id)),
            Seat::Guest => self.winners.contains(&(slot, Seat::Guest)),
            Seat::Out => false,
        }
    }

    /// The guest in `slot` was saved as profile `id`: the crown goes with it.
    pub fn saved(&mut self, slot: usize, id: ProfileId) {
        for winner in &mut self.winners {
            if *winner == (slot, Seat::Guest) {
                winner.1 = Seat::Profile(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_wears_it_anywhere_until_someone_else_wins() {
        let (anna, ben) = (1, 2);
        let mut crown = Crown::default();
        assert!(!crown.wears(0, Seat::Profile(anna)));
        crown.won(vec![(0, Seat::Profile(anna))]);
        assert!(crown.wears(0, Seat::Profile(anna)));
        // In another slot next time: still wearing it.
        assert!(crown.wears(1, Seat::Profile(anna)));
        assert!(!crown.wears(0, Seat::Profile(ben)));
        // Nobody won: it stays.
        crown.won(Vec::new());
        assert!(crown.wears(1, Seat::Profile(anna)));
        crown.won(vec![(1, Seat::Profile(ben))]);
        assert!(!crown.wears(0, Seat::Profile(anna)));
        assert!(crown.wears(1, Seat::Profile(ben)));
    }

    #[test]
    fn a_guest_wears_it_in_its_slot_and_takes_it_when_saved() {
        let mut crown = Crown::default();
        crown.won(vec![(1, Seat::Guest), (2, Seat::Profile(3))]);
        assert!(crown.wears(1, Seat::Guest));
        assert!(!crown.wears(0, Seat::Guest));
        assert!(!crown.wears(1, Seat::Out));
        crown.saved(1, 9);
        assert!(!crown.wears(1, Seat::Guest));
        assert!(crown.wears(3, Seat::Profile(9)));
        assert!(crown.wears(2, Seat::Profile(3)));
    }
}
