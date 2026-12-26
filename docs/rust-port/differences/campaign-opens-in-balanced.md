# A campaign opens in the Balanced view, and the view stays the one you chose

- Part: Playing
- Why: outside a fight the page opened with panels 280 pixels wide, which is none of Board, Balanced and
  Story, so none was marked. A fight's map changed it to Balanced, and the fight's end changed it back,
  unless the player had chosen a view. In the narrow panels the Party panel laid its cards side by side and
  cut the companion off.
- Test: `tests/frontend_views.browser.cjs`.

A campaign now opens in Balanced, with a fight on or not, and one view is always marked while the panels show.
The view the player chose stays marked, and keeps its share of the window, when the window changes size. A
width the player drags to counts as the view it is nearer to, and stays as dragged. The Party panel puts its
cards in as many rows as they need instead of scrolling sideways, for a party of any size, and a class and
level with no room beside the name has a line of its own.
In a small window a large party takes a second row, and the panel scrolls down to it.
