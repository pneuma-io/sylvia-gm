# The guides cover a Claude subscription, and one with nothing connected leads back

- Part: Playing
- Why: "Connect your AI" offered no Claude subscription (#1316), and its last step asked a player with
  nothing connected to choose a model from an empty list (#1317).
- Test: `tests/frontend_tutorials.browser.cjs` (`the Claude lesson follows the Accounts page and names
  its controls as the page does`, `with nothing connected the default step leads back to the choices`).

The choices are the Models page's, in its order. The new lesson, "Connect a Claude subscription", is
also in Tutorials and on the Claude side of the Accounts page. It starts nothing by itself: the player
presses each button. With no saved model, "Set your default" says so and offers "Choose a connection".
