# A panel may hold 32 controls

- Part: Rulesets, packages and other content
- Why: a panel took at most 24, and SRD Lite's combat map has reached 25: standing up, dropping Prone and a
  class feature used on a creature are each a control of their own.
- Test: `sylvia-domain` `a_surface_declares_at_most_32_actions`

A Ruleset may declare up to 32 `actions` on one panel. Nothing changes for a package with fewer.
