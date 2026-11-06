//! The slot facts of a launch: how many requests the server runs at once and how much context one
//! slot gets. The type lives here, below the launch plan that carries it; reading the numbers out
//! of a command's arguments is `model_slots`, which re-exports the type.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModelSlots {
    /// The slot count the launch states explicitly (`--parallel N`, `-np N`). `None` when the
    /// flag is absent or not a positive number: the server then picks its own default.
    pub parallel_slots: Option<u32>,
    /// What one slot can hold. `None` when the slot count is unknown, when the backend does not
    /// divide its context by slot count, when a unified KV pool lets slots share the total, or
    /// when a shared pool's size is not a number (NInfer `--kv-capacity auto`).
    ///
    /// For a context split across slots (llama.cpp) the figure is the plain division
    /// `context / slots`; llama.cpp pads a slot up to a multiple of 256 tokens, so the real window
    /// may be marginally larger, never smaller. For a shared pool (NInfer) it is the pool divided
    /// by the slots and capped at the per-request limit, the share every slot can count on when
    /// all of them are busy.
    pub slot_context: Option<u32>,
}

impl ModelSlots {
    /// Whether the launch states a slot count above one. The one reading of "several slots": an
    /// absent option, a count of zero or one, an auto spelling (llama.cpp's `-1`) and a value that
    /// is no number are not several, whatever the engine then runs by default. What a launch with
    /// several slots loses (the slot-save prompt cache, its staging, the conversation export) is
    /// decided from this.
    pub(crate) fn is_several(&self) -> bool {
        self.parallel_slots.is_some_and(|slots| slots > 1)
    }
}

/// How an engine shares its context between slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotPolicy {
    /// The context is divided evenly: a slot holds its share and no more (llama.cpp without a
    /// unified KV cache).
    SplitEvenly,
    /// One pool serves every slot: a request may use what the others leave (llama.cpp with a
    /// unified KV cache, NInfer).
    SharedPool,
    /// Every slot gets the whole context, so the memory grows with the slot count (Strata,
    /// PolyStrata).
    Replicated,
}

impl SlotPolicy {
    /// The word `/models` publishes.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::SplitEvenly => "split_evenly",
            Self::SharedPool => "shared_pool",
            Self::Replicated => "replicated",
        }
    }
}

/// What a launch runs at once, as the server will: not only the count the arguments state
/// (`ModelSlots::parallel_slots`) but the one the engine uses when they state none, and how the
/// context is shared. Both follow from the built command and the engine's declarations alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SlotShape {
    /// The slot count the launch states, else the engine's default; `None` when the engine has
    /// no default to name.
    pub effective_slots: Option<u32>,
    /// `None` for an engine that does not divide its context.
    pub policy: Option<SlotPolicy>,
}

/// The KV pool a launch's slots draw on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pool {
    /// No pool is shared: every slot has memory of its own, or the engine divides its context.
    #[default]
    None,
    /// One pool of this many tokens serves every slot.
    Tokens(u64),
    /// There is a pool and its size is not a number the launch states (`--kv-capacity auto` sizes
    /// it from free memory at start).
    Unknown,
}

/// How much a request may use and what the slots share, from the built command and the row's
/// context: the figures a gateway admits against before the server is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SlotWindow {
    /// The most tokens one request may use; `None` when the launch does not say or the row has no
    /// context to say it against.
    pub request_ceiling: Option<u32>,
    pub pool: Pool,
}
