// @ts-check
// What the starting screens show while Sylvia GM starts: in the native starting window (src/splash)
// and in the page's own starting overlay (loading-screen.js).
//
// The messages are jokes, not progress: none may claim a real step has finished. Keep them short,
// tabletop-flavoured and Ruleset-neutral, one quoted message per line, with no double quotes or
// backslashes inside; the starting window reads this file line by line. The window always opens on
// one of the first two; after that the order is shuffled, with no repeat until every message has shown.
window.SylviaLoadingMessages = Object.freeze([
  'Finding figurines',
  'Planning boss fights',
  'Bribing the dice',
  'Arguing with the dice',
  'Warming up the lucky dice',
  'Checking under the sofa for dice',
  'Building the dice tower',
  'Unrolling the battle map',
  'Drawing secret passages',
  'Hiding the trapdoors',
  'Folding cardboard castles',
  'Painting the last miniature',
  'Lining up the figurines',
  'Gluing the boss back together',
  'Sharpening the pencils',
  'Fetching more graph paper',
  'Sorting the snacks',
  'Hiding the good snacks',
  'Putting the kettle on',
  'Pulling up extra chairs',
  'Hiding behind the GM screen',
  'Shuffling the plot twists',
  'Rehearsing dramatic voices',
  "Practising the villain's laugh",
  'Writing riddles nobody will solve',
  'Naming the shopkeeper',
  'Inventing a mysterious stranger',
  'Planting rumours',
  'Choosing the weather',
  'Polishing the treasure',
  'Labelling suspicious bottles',
  'Leaving one door unlocked',
  'Oiling the squeaky hinges',
  'Briefing the background characters',
  'Calibrating the plot armour',
  'Hiding clues in plain sight',
  'Preparing a red herring',
  "Tidying the villain's lair",
  'Teaching the minions to march',
  'Giving the henchmen a pep talk',
  'Practising the dramatic pause',
  'Counting the doors (again)',
  'Prepping a side quest nobody asked for',
  'Losing the map, then finding it',
  'Polishing the plot hooks',
  'Saving a seat for the latecomer',
  'Making the boss a tiny bit tougher',
  'Pretending this was all planned',
]);

// The casts of miniatures, named <category>-<cast>; each has assets/start/<name>-h1.png to -h4.png
// and -boss.png. The starting window keeps the same list, in the same order.
window.SylviaStartCasts = Object.freeze([
  'chibi-fantasy',
  'chibi-modern',
  'chibi-scifi',
  'chibi-mob',
  'chibi-investigators',
  'chibi-pirates',
  'chibi-western',
  'chibi-cyberpunk',
  'chibi-heist',
]);
