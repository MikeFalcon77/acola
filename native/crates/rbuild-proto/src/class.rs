//! Priority classes (D7).

/// The queue a message is sent from. Classes are strictly ordered within a direction: a lower
/// number always goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    C0,
    C1,
    C2,
    C3,
    C4,
    C5,
    U0,
    U1,
    U2,
    U3,
    U4,
}

impl Class {
    pub const ALL: &'static [Class] = &[
        Class::C0,
        Class::C1,
        Class::C2,
        Class::C3,
        Class::C4,
        Class::C5,
        Class::U0,
        Class::U1,
        Class::U2,
        Class::U3,
        Class::U4,
    ];

    /// Rank within its direction: 0 is sent first.
    pub fn rank(self) -> u8 {
        match self {
            Class::C0 | Class::U0 => 0,
            Class::C1 | Class::U1 => 1,
            Class::C2 | Class::U2 => 2,
            Class::C3 | Class::U3 => 3,
            Class::C4 | Class::U4 => 4,
            Class::C5 => 5,
        }
    }

    /// Local → remote classes are C, remote → local ones U.
    pub fn is_local_to_remote(self) -> bool {
        matches!(
            self,
            Class::C0 | Class::C1 | Class::C2 | Class::C3 | Class::C4 | Class::C5
        )
    }

    /// Bulk classes are paced by the bulk window and may use the extra lanes (D4, D8).
    pub fn is_bulk(self) -> bool {
        matches!(
            self,
            Class::C3 | Class::C4 | Class::C5 | Class::U3 | Class::U4
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Class::C0 => "C0",
            Class::C1 => "C1",
            Class::C2 => "C2",
            Class::C3 => "C3",
            Class::C4 => "C4",
            Class::C5 => "C5",
            Class::U0 => "U0",
            Class::U1 => "U1",
            Class::U2 => "U2",
            Class::U3 => "U3",
            Class::U4 => "U4",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Class::C0 => "control: drives the other side's pacing and correctness; tiny",
            Class::C1 => "demand metadata: a process is blocked; metadata unblocks further lookups",
            Class::C2 => "demand data: a process is blocked",
            Class::C3 => "predicted metadata: cheapest bytes, highest hit value",
            Class::C4 => "predicted data within the horizon (D12)",
            Class::C5 => {
                "speculative: pushes below the confidence threshold, only into idle bandwidth; \
                 the predictor demotes C4 pushes here"
            }
            Class::U0 => "control",
            Class::U1 => "demand: a process is blocked, or the user watches its output (D21)",
            Class::U2 => "hints: steer pushes; worthless when late, harmless when lost",
            Class::U3 => "journal: ordered, small",
            Class::U4 => "result data: drains when demand is idle, and at the end",
        }
    }
}
