"""Python's owner process with fixed provider-session identities. Reference tooling only.

check.sh records the comparison sessions whose `env` sets SYLVIA_GM_FIXED_IDS through this file
instead of `-m sylvia_gm.interfaces.owner_process`. With the variable set, the modules whose
`uuid.uuid4()` the Rust owner draws from its provider session adapter's identity source draw
from one fixed sequence instead; the Rust owner's test-only `fixed-ids` feature
(`crates/sylvia-owner/src/provider_adapter.rs`) draws the same one. Initiative is seeded from
action identities, so with both fixed, a combat session plays the same turns on either owner.

Draw `n` of seed `s` is `uuid.UUID(bytes=sha256(f"{s}:{n}")[:16], version=4)`. Without the
variable this is the ordinary owner process.
"""

from __future__ import annotations

import hashlib
import itertools
import os
import runpy
import uuid as uuid_module

SEED_VARIABLE = "SYLVIA_GM_FIXED_IDS"


class FixedUuids:
    """`uuid` for the patched modules: its `uuid4()` draws the fixed sequence."""

    def __init__(self, seed: str) -> None:
        self._seed = seed
        self._next = itertools.count()

    def __getattr__(self, name: str) -> object:
        return getattr(uuid_module, name)

    def uuid4(self) -> uuid_module.UUID:
        digest = hashlib.sha256(f"{self._seed}:{next(self._next)}".encode()).digest()
        return uuid_module.UUID(bytes=digest[:16], version=4)


def install(seed: str) -> None:
    from sylvia_gm.agent import (
        _actor_decisions,
        _context_ledger,
        _provider_session,
        _provider_turn_phases,
    )

    # One sequence for all of them, as the Rust adapter's one identity source.
    fixed = FixedUuids(seed)
    for module in (_actor_decisions, _context_ledger, _provider_session, _provider_turn_phases):
        module.uuid = fixed  # type: ignore[attr-defined]


if __name__ == "__main__":
    seed = os.environ.get(SEED_VARIABLE)
    if seed:
        install(seed)
    runpy.run_module("sylvia_gm.interfaces.owner_process", run_name="__main__", alter_sys=True)
