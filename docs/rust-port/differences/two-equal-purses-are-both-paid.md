# Two equal purses are both paid

- Part: Playing
- Why: when the Game Master saved two purses of 15 gold as two entries, `15_gp` and `15_gp`, the
  character got 15 gold: the second only raised a count that the coins' name then overruled.
- Test: `purses_received_one_by_one_are_each_paid`.

Each purse named by its amount becomes that many coins as it is received, so equal ones add up. A
purse that would take the pack over the 10,000 coins it counts keeps its name, as before; a second
one of the same name is refused with "Write gp with the number of coins as its quantity".
