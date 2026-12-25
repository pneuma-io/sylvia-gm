# Two purses of 15 gold can't be saved as one

- Part: Playing
- Why: when the Game Master saved coins received as `15_gp` with a quantity of 2, the character got
  15 gold: the name's own number was read and the quantity ignored.
- Test: `coins_received_by_an_amounts_name_are_counted_once_or_written_plainly`.

A name that already holds an amount of coins can't also be counted. The refusal says how to write
it, "Write gp with the number of coins as its quantity", and the Game Master sends it again. One
such entry is still the coins it names.
