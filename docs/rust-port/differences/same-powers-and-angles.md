# The rules' powers and angles come out the same on every system

- Part: Playing
- Why: each system's own maths library rounds the last digit of a power, a sine, a cosine or an angle
  its own way, so the same way round a creature left 27.054960859997692 ft on a web page and
  27.054960859997696 ft in the app, and Windows and Linux differed too.
- Test: `an_angle_is_the_same_on_every_system` in `crates/sylvia-engine/src/float_math.rs`, and
  `a_power_is_the_same_on_every_system` in `crates/sylvia-engine/src/expr/ops.rs`.

Sylvia now computes them itself, in `crates/sylvia-engine/src/float_math.rs`: a square, a root and an
inverse exactly, every other power and the angles with one library built into the program. A result
can differ from before in its last digit.
