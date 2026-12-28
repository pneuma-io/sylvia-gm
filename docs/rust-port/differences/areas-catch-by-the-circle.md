# An area query can count each creature as the circle it controls, standing or along a move

- Part: Rulesets, packages and other content
- Why: a ruleset could only ask which bodies an area touches as they are drawn, often much narrower than the space a creature controls, and had to work out itself where a move goes into an area.
- Test: `spatial_areas_by_circle` `every_shape_catches_a_creature_whose_circle_touches_it`, `a_move_says_where_the_circle_goes_in_and_out`

An `area` query takes optional `circles`: creatures with the radius each controls, and for one that moves, where it
starts and ends. A creature that moves is returned with the parts of its move at which it first and last touches the
area. The query also takes several shapes at once. Without these it answers as before.
