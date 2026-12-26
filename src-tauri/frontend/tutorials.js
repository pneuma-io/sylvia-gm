// @ts-check
/* Optional guidance owns UI preferences only. Application commands remain with the player. */
(function (/** @type {any} */ root) {
  'use strict';
  const STORAGE_KEY = 'sylvia-gm-tutorials-v1';
  const LEGACY_KEY = 'sylvia-gm-home-tutorial-v1';
  /**
   * @typedef {{ title: string, copy: string, target?: string, ready?: string, interviewUntil?: string, require?: string,
   *   event?: string, click?: string, change?: string, waiting?: string, action?: [string, string],
   *   actionUnless?: string, routes?: [string, string][],
   *   otherwise?: { without: string, copy: string, back: string } }} TutorialStep
   * @typedef {{ title: string, summary: string, time: string, route: string, steps: TutorialStep[], connection?: boolean }} Lesson
   * @typedef {{ status: string, index: number }} LessonProgress
   * @typedef {{ id: string, index: number, reviewing?: boolean, alreadyDone?: string[] }} ActiveLesson
   * @typedef {{ document: Document, storage?: Storage, context: () => JsonRecord,
   *   navigate: (route: string) => unknown, readStarters?: () => Promise<void> }} TutorialOptions
   */
  /** @param {string} title @param {string} copy @param {Partial<TutorialStep>} [extra] @returns {TutorialStep} */
  const step = (title, copy, extra = {}) => ({ title, copy, ...extra });
  /** @type {Record<string, Lesson>} */
  const lessons = {
    home: {
      title: 'Find your way around',
      summary: 'Meet Sylvia and find your next step.',
      time: '1 min',
      route: 'home',
      steps: [
        step(
          'Hi, I’m Sylvia.',
          'Oh, there you are! I’m Sylvia. I’ll be your Game Master, your guide around here, and probably an accomplice to a few questionable plans. Let’s find you an adventure. You can pause this tour whenever you like.',
        ),
        step(
          'Ready campaigns',
          'Eager to get going? Me too! These adventures already have a party packed and ready. Take a peek at everyone before we make your own campaign copy.',
          { target: '#home-ready-campaign-btn' },
        ),
        step(
          'New Campaign',
          'This is where we make an adventure yours. Choose the rules, world and characters in the Campaign Interview. I’ve got compatible starter characters if you’d like a little head start.',
          { target: '#home-new-campaign-btn' },
        ),
        step(
          'Build Something',
          'Got a character idea you can’t leave alone? Bring it to Builder. We can create or change reusable characters, adventures, worlds and Rulesets here.',
          { target: '#home-build-btn' },
        ),
        step(
          'Settings and help',
          'My knobs and dials live here: AI connections, appearance, and the rest. And if you forget where something is, come find me in Tutorials. I’m happy to show you again.',
          { target: '#home-settings-btn' },
        ),
      ],
    },
    connect: {
      title: 'Connect your AI',
      summary: 'Understand the choices and connect a model.',
      time: '2–4 min',
      route: 'models',
      steps: [
        step(
          'What powers Sylvia?',
          'A little setup, then we play! Your chosen AI model does my thinking and storytelling during a real adventure. Running it is called inference. I send it your messages and relevant game content; your campaign is saved here on this computer.',
        ),
        step(
          'Choose a connection',
          'Let’s find the connection that suits you. With a supported ChatGPT or Claude subscription you need no API key. API services have their own accounts and billing. Or we can connect a model server you already run. The service sets its availability and usage limits.',
          {
            routes: [
              ['subscription', 'ChatGPT subscription'],
              ['claude', 'Claude subscription'],
              ['api', 'API service'],
              ['local', 'Local model server'],
            ],
          },
        ),
        step(
          'Set your default',
          'Found a model you like? Select it here and choose Save defaults. That’s what I’ll use for new chats. Existing chats keep their own model, so this won’t change an adventure already underway.',
          {
            target: '.chat-default-fields, #model-choice',
            ready: 'modelReady',
            waiting: 'Save a default model to continue.',
            action: ['models', 'Open Models'],
            otherwise: {
              without: 'hasModels',
              copy: 'There’s no model to choose yet, because nothing is connected. Let’s go back and pick a connection first; then I’ll help you set your default here.',
              back: 'Choose a connection',
            },
          },
        ),
      ],
    },
    subscription: {
      title: 'Connect a ChatGPT subscription',
      summary: 'Sign in, save a model and choose your default.',
      time: '2–4 min',
      route: 'accounts',
      connection: true,
      steps: [
        step(
          'Use your ChatGPT account',
          'Already have a supported ChatGPT subscription? We can use it through Codex, without an API key. Your account’s eligibility and usage limits still apply. I’ll show you the steps; you decide when to sign in.',
        ),
        step(
          'Sign in through your browser',
          'Choose Sign in with ChatGPT, then finish sign-in and consent in your browser. I’ll be right here when you come back. If it didn’t finish, use Refresh status or try signing in again.',
          {
            target: '[data-chatgpt-action="login"], #chatgpt-connection-status',
            ready: 'signedIn',
            waiting: 'Waiting for Sylvia to confirm that you are signed in.',
            action: ['accounts', 'Open ChatGPT account'],
          },
        ),
        step(
          'Save an available model',
          'There’s our model list! Pick one available to your account and choose Add model. Advanced values can stay automatic unless you need to change them. Adding a model doesn’t send a campaign message.',
          {
            target: '#chatgpt-model-choice, #models-overview',
            ready: 'subscriptionModel',
            waiting: 'Save a ChatGPT model to continue.',
            action: ['accounts', 'Open ChatGPT account'],
          },
        ),
        step(
          'Use it for new chats',
          'One last little choice: under Default for new chats, select your saved model and choose Save defaults. Now new chats know what to use. Your existing campaigns keep their own model.',
          {
            target: '.chat-default-fields, #model-choice',
            ready: 'modelReady',
            waiting: 'Choose and save your default model.',
            action: ['models', 'Open Models'],
          },
        ),
      ],
    },
    claude: {
      title: 'Connect a Claude subscription',
      summary: 'Sign in through Claude Code, save a model and choose your default.',
      time: '2–4 min',
      route: 'claude',
      connection: true,
      steps: [
        step(
          'Use your Claude account',
          'Already have a Claude subscription? We can use it through Claude Code, Anthropic’s official app, without an API key. I keep my own copy of it, so any Claude Code you already use stays as it is. Your account’s access and usage limits still apply. I’ll show you the steps; you decide when to sign in.',
        ),
        step(
          'Set up Claude Code and sign in',
          'Choose Check Claude Code. If my copy isn’t here yet, choose Install Claude Code for Sylvia; the download is a few hundred MB. Then choose Sign in with Claude Code and finish in your browser. I’ll be right here when you come back.',
          {
            target: '#claude-connection-card',
            ready: 'claudeSignedIn',
            waiting: 'Waiting for Sylvia to confirm that you are signed in.',
            action: ['claude', 'Open Claude account'],
          },
        ),
        step(
          'Add a model',
          'Now pick a model. Choose one of the names under the box, or type the one you want, then choose Add model. Claude Code checks whether your account can use it when we first play, so saving it here doesn’t confirm that.',
          {
            target: '#claude-model-card, #models-overview',
            ready: 'claudeModel',
            waiting: 'Save a Claude model to continue.',
            action: ['claude', 'Open Claude account'],
          },
        ),
        step(
          'Use it for new chats',
          'One last little choice: under Default for new chats, select your saved model and choose Save defaults. Now new chats know what to use. Your existing campaigns keep their own model.',
          {
            target: '.chat-default-fields, #model-choice',
            ready: 'modelReady',
            waiting: 'Choose and save your default model.',
            action: ['models', 'Open Models'],
          },
        ),
      ],
    },
    api: {
      title: 'Connect an API service',
      summary: 'Use a service account and API key.',
      time: '2–4 min',
      route: 'api',
      connection: true,
      steps: [
        step(
          'An API connection',
          'An API key lets me make requests to a service on your behalf. It has its own access, billing and limits, so check those before our adventure. A chat subscription and API access are different connection choices.',
        ),
        step(
          'Choose your service',
          'Let’s start with the service you use. Open service setup if you need its account or key page. Named services fill in their usual address; only use a custom address when your service asks for one.',
          { target: '#provider-preset', change: '#provider-preset', action: ['api', 'Open API setup'] },
        ),
        step(
          'Connect and find models',
          'Psst. Your API key belongs only in the API key field, never in our chat. Enter it here, then choose Find models. If discovery fails, check the connection details and the service’s error before trying again.',
          {
            target: '#provider-connection-step',
            ready: 'modelEditorReady',
            waiting: 'Find models or choose manual entry to continue.',
            action: ['api', 'Open API setup'],
          },
        ),
        step(
          'Save your model',
          'Pick a model and save it. You can leave advanced context and output values automatic when the service supplies them. One connection can hold several models, so you’re free to try another later.',
          {
            target: '#provider-model-step, #models-overview',
            ready: 'hasModels',
            waiting: 'Save a model to continue.',
          },
        ),
        step(
          'Choose your default',
          'Nearly there! Select your saved model and choose Save defaults. When we play, your messages and relevant campaign content go to that service. Existing chats keep their own model.',
          {
            target: '.chat-default-fields, #model-choice',
            ready: 'modelReady',
            waiting: 'Save a default model to continue.',
            action: ['models', 'Open Models'],
          },
        ),
      ],
    },
    local: {
      title: 'Connect a local model server',
      summary: 'Connect a server you already run.',
      time: '2–4 min',
      route: 'local',
      connection: true,
      steps: [
        step(
          'Bring your running server',
          'Bringing your own model server? Start it first, then I can connect. It runs inference on its own hardware. A server on another computer receives the content we send to it. This guide won’t install or download a model.',
        ),
        step(
          'Find the service',
          'Choose your server type. Detect local services can help find a running one, or you can enter its address. Keep the server’s instructions handy for authentication and model availability.',
          { target: '#provider-preset', change: '#provider-preset', action: ['local', 'Open local setup'] },
        ),
        step(
          'Find and save a model',
          'Choose Find models, pick one your server can run, and save it. If discovery isn’t supported, enter its exact model identifier manually. Then we can give new chats a default.',
          {
            target: '#provider-continue-btn, #provider-model-step, #models-overview',
            ready: 'hasModels',
            waiting: 'Save a model to continue.',
          },
        ),
        step(
          'Choose your default',
          'Nearly there! Select your saved model and choose Save defaults. When we play, your messages and relevant campaign content go to that service. Existing chats keep their own model.',
          {
            target: '.chat-default-fields, #model-choice',
            ready: 'modelReady',
            waiting: 'Save a default model to continue.',
            action: ['models', 'Open Models'],
          },
        ),
      ],
    },
    starter: {
      title: 'Start your first adventure',
      summary: 'Open an adventure marked for new players.',
      time: '2–4 min',
      route: 'starter',
      steps: [
        step(
          'Pick your adventure',
          'Here we are! Home shows an adventure that’s good to begin with. Choose Start, and I’ll open the Campaign Interview with its rules, world and story already picked. Nothing plays until you say so.',
          {
            target: '#home-starters',
            ready: 'interview',
            waiting: 'Choose Start yourself, or pause this lesson.',
            action: ['starter', 'Show the adventure'],
          },
        ),
        step(
          'Look it over',
          'The rules, world and adventure are chosen for you, and so is a name for your campaign. There’s nothing you need to write. Change anything you like, or just choose Continue.',
          { target: '#construction-next-btn', interviewUntil: 'name', require: 'interview' },
        ),
        step(
          'Choose your character',
          'This is where we meet your character! Open the list and pick one who sounds like fun; a preview appears below. The ready-made ones can play just as they are, or you can create your own. Then Continue.',
          {
            target: '#rift-archetype, #no-ruleset-party, #construction-next-btn',
            interviewUntil: 'participants',
            require: 'interview',
          },
        ),
        step(
          'Boundaries and requests',
          'Is anything off limits, or is there something you’d enjoy? Tell me here. You can also leave all of this as it is and choose Continue.',
          {
            target: '#construction-boundaries, #construction-no-requests',
            interviewUntil: 'specific_requests',
            require: 'interview',
          },
        ),
        step(
          'Begin when you’re ready',
          'This is the exciting bit! Choose Ready to Begin, then confirm the model, effort and speed I should use. Your campaign is saved on this computer, and I set the opening scene with your AI service.',
          {
            target: '#construction-review',
            ready: 'campaign',
            waiting: 'Choose Ready to Begin yourself, or pause this lesson.',
          },
        ),
      ],
    },
    ready: {
      title: 'Start a ready campaign',
      summary: 'Preview an adventure and its prepared party.',
      time: '2–3 min',
      route: 'ready',
      steps: [
        step(
          'Choose an adventure',
          'Ooh, which adventure shall we try? Open the list to see them all. Choose one and a line about its story appears below, so look at as many as you like and pick whichever sounds like fun.',
          { target: '#ready-campaign-choice' },
        ),
        step(
          'Meet your party',
          'Come meet your travelling companions! The preview shows your character and the rest of the party. Expand a character preview to learn more. We’re only looking for now; Start makes your own editable campaign copy.',
          { target: '#ready-campaign-party' },
        ),
        step(
          'Name your campaign',
          'Give our adventure a name, or keep the suggestion. Want to change the party first? Customize opens the Campaign Interview with independent copies you can edit. Until you choose Start or Customize, we’re only browsing.',
          { target: '#ready-campaign-name' },
        ),
        step(
          'Start when you’re ready',
          'This is the exciting bit! Choose Start this campaign when you’re ready, then confirm the model, effort and speed I should use. Your copy is set up on this computer first, then I set the opening scene with your AI service. If that fails, your campaign is still saved, so we can reopen it and carry on.',
          {
            target: '#ready-campaign-start',
            event: 'ready-started',
            waiting: 'Start the campaign yourself, or pause this lesson.',
            action: ['ready', 'Open Ready campaigns'],
          },
        ),
      ],
    },
    play: {
      title: 'Play with your Game Master',
      summary: 'Take an action and talk directly to Sylvia.',
      time: '3–5 min',
      route: 'session',
      steps: [
        step(
          'Open your adventure',
          'Ready for our first scene? Open a campaign from Home, or start a Ready campaign. You get to make your own choices here; this lesson doesn’t need a particular answer from me.',
          {
            ready: 'campaign',
            waiting: 'Open a Game Master campaign to continue.',
            action: ['home', 'Choose a campaign'],
          },
        ),
        step(
          'Read the scene',
          'Here’s where our story unfolds. I’ll describe the situation, then you choose what to do. Let my response finish before your next action. There’s no rush; have a look around.',
          { target: '#chronology', require: 'campaign' },
        ),
        step(
          'Make your first choice',
          'Your turn! Tell me what your character says or attempts, in your own words. Then choose Send. It uses your selected AI service. I won’t type or send anything for you. Go on, surprise me.',
          {
            target: '#player-input',
            event: 'player-message',
            require: 'campaign',
            waiting: 'Send an action in your campaign, or skip this step.',
          },
        ),
        step(
          'Talk to Sylvia out of character',
          'Need to talk to me instead of someone in the story? Open OOC note. A correction, preference or question there accompanies your next message without becoming your character’s dialogue. You can just look at the control for now.',
          { target: '#ooc-note', click: '#ooc-note > summary', require: 'campaign' },
        ),
        step(
          'Check your character and belongings',
          'Let’s check what you’ve got. Game panels show the state recorded by your game, including your character and inventory where available. Each Ruleset chooses its own panels, so a narrative campaign shows different ones.',
          { target: '#ruleset-panel-host', require: 'campaign' },
        ),
      ],
    },
    combat: {
      title: 'Use the combat controls',
      summary: 'Learn SRD Lite selection, actions and results during a fight.',
      time: '5–8 min',
      route: 'session',
      steps: [
        step(
          'Learn during a fight',
          'Time to learn the combat controls! They belong to SRD Lite, Sylvia’s bundled Ruleset from the SRD, and they appear when a fight starts. We’ll practise in your actual game, so I won’t start a fight or take an action for you. Other Rulesets can work differently.',
          {
            ready: 'combatActive',
            waiting: 'Play on: this lesson continues when your next fight starts and the combat map appears.',
            action: ['home', 'Choose a campaign'],
            actionUnless: 'combatGuide',
          },
        ),
        step(
          'Find the map and your character',
          'First, find your character on the combat map. The map and the Party panel show whose turn it is and what each character has left. Selecting a character or target doesn’t spend an action. We’re just getting our bearings.',
          { target: '[data-tactical-actor], [data-party-select-actor], #ruleset-panel-host', require: 'combatActive' },
        ),
        step(
          'Movement and targets',
          'Pick a movement or attack option, then a destination or target. Take a look at the preview: range, cost, and whether the action is available. That’s our plan; nothing has been committed yet.',
          {
            target: '[data-tactical-action], [data-tactical-target], #ruleset-panel-host',
            click: '[data-tactical-action], [data-tactical-target]',
            require: 'combatActive',
          },
        ),
        step(
          'Spend actions deliberately',
          'Happy with the plan? Confirm the actions you actually want. If you’ve queued several, review the sequence and use Execute. This changes your real campaign and can spend movement or resources, so the final choice is yours.',
          {
            target: '[data-sequence-run], [data-panel-action-id], #ruleset-panel-host',
            event: 'action-committed',
            require: 'combatActive',
            waiting: 'Commit an available action yourself, or skip this step.',
          },
        ),
        step(
          'Read the result',
          'Let’s see what happened. The recorded result is what counts, whether it’s a hit, a miss, or a rejected action. Expand the calculation if you’re curious. You don’t need a lucky roll to finish my lesson.',
          { target: '#chronology .result-card, #chronology', require: 'combatActive' },
        ),
        step(
          'Finish your turn',
          'Before you hand the turn over, check your remaining resources. Use the game’s turn control when it’s available. If my response fails after an action is committed, recover the reply; we don’t want to take that action twice.',
          { target: '.map-end-turn, #ruleset-panel-host', require: 'combatActive' },
        ),
      ],
    },
    customize: {
      title: 'Customize a campaign',
      summary: 'Choose content, starter characters and your boundaries.',
      time: '5–8 min',
      route: 'interview',
      steps: [
        step(
          'Open a Campaign Interview',
          'Let’s make this one yours. Choose New Campaign, or Customize in Ready campaigns, to create a saved Draft. You can return to it later. I’ll wait for you to choose; this guide won’t create one for you.',
          {
            ready: 'interview',
            waiting: 'Open New Campaign or choose Customize yourself.',
            action: ['home', 'Open Home'],
          },
        ),
        step(
          'Choose the rules and world',
          'How shall our game work, and where are we going? SRD Lite, tabletop rules from the SRD for rolls, combat and spells, is chosen for you, with a world that suits it. Change either if you like. No Ruleset gives us narrative play without game mechanics. Continue when you’re happy.',
          { target: '#construction-package, #construction-setting', interviewUntil: 'setting', require: 'interview' },
        ),
        step(
          'Choose an adventure',
          'Pick an adventure from its spoiler-free premise, and check what kind of party it needs. Keep the suggested campaign name or give it your own, then Continue. If a world or adventure has questions of its own, I’ll ask them next.',
          { target: '#construction-template, #construction-name', interviewUntil: 'name', require: 'interview' },
        ),
        step(
          'Choose your character',
          'This is where we meet your character! Preview a starting character or choose a saved one, and edit a copy in Builder if you like. If the adventure is written around a main character, they stay; choose your companions, then Continue.',
          {
            target: '#starter-character-preview, #rift-archetype, #rift-companions, #no-ruleset-party',
            interviewUntil: 'participants',
            require: 'interview',
          },
        ),
        step(
          'Boundaries, preferences and requests',
          'Tell me what’s off limits, what you’d enjoy, and anything else you want. Boundaries are hard limits; Preferences guide the experience more softly. Leave No additional requests ticked if that’s everything, then Continue.',
          {
            target: '#construction-boundaries, #construction-no-requests',
            interviewUntil: 'specific_requests',
            require: 'interview',
          },
        ),
        step(
          'Review before beginning',
          'Take one last look at our spoiler-free setup. Ready to Begin starts play; Keep Building lets us prepare some more. Your independent Builder chats stay available. You can finish my lesson without starting the adventure yet.',
          { target: '#construction-review', require: 'interview' },
        ),
      ],
    },
    builder: {
      title: 'Create with Builder',
      summary: 'Make reusable content and use it in a campaign.',
      time: '5–8 min',
      route: 'session',
      steps: [
        step(
          'Open Builder',
          'Oh, I do love a good character idea. Open Build Something on Home, or Edit a copy in Builder from a starter preview. Builder uses your chosen AI service. Start the chat whenever you’re ready.',
          { ready: 'builder', waiting: 'Open an independent Builder chat to continue.', action: ['home', 'Open Home'] },
        ),
        step(
          'Describe the change',
          'Tell Builder what you have in mind, in ordinary language. A starter character’s personality or background is a nice first project. Review the proposed changes before accepting anything that changes your intent.',
          {
            target: '#player-input',
            event: 'builder-message',
            require: 'builder',
            waiting: 'Send your request yourself, or skip this step.',
          },
        ),
        step(
          'Review and save',
          'Let’s give your creation a proper home. Answer Builder’s questions, review the work, and ask it to validate and save the finished content to your reusable library. An unfinished chat isn’t a saved character or adventure yet.',
          { target: '#chronology', require: 'builder' },
        ),
        step(
          'Use your saved content',
          'Now we can bring it into a game! Return to the Campaign Interview and choose your compatible saved content. The Interview keeps its own place while you work in Builder. Editing a reusable source won’t automatically change existing campaigns.',
          { target: '#home-btn' },
        ),
      ],
    },
    layout: {
      title: 'Arrange your play space',
      summary: 'Choose views and arrange game panels.',
      time: '2–4 min',
      route: 'session',
      steps: [
        step(
          'Open a campaign',
          'Let’s get you comfortable. Open a campaign with game panels. We’re arranging your screen here, so these layout changes won’t take game actions.',
          {
            ready: 'campaign',
            waiting: 'Open a campaign to arrange its panels.',
            action: ['home', 'Choose a campaign'],
          },
        ),
        step(
          'Try Story and Board',
          'More room for our conversation, or more room for the game panels? Story and Board let you choose. Try either view; nothing says you have to keep it that way.',
          { target: '#view-switch', click: '[data-view-mode]', require: 'campaign' },
        ),
        step(
          'Resize your workspace',
          'A little more elbow room? Drag the divider between Story and the game panels. The message box resizes from its top edge too. Focus a divider to use its keyboard controls.',
          { target: '#sidebar-resize-handle, #composer-resize-handle', require: 'campaign' },
        ),
        step(
          'Arrange a panel',
          'Open a panel’s arrangement menu. Move it, group it into tabs, or give it a window of its own. Each panel lives in one place at a time. Close an extra game window and its panels return to the sidebar.',
          { target: '[data-panel-menu], #ruleset-panel-host', click: '[data-panel-menu]', require: 'campaign' },
        ),
        step(
          'Keep or restore a layout',
          'Make yourself at home. Save your Ruleset default, restore your own layout, or return to the Ruleset’s original arrangement. Campaign layout choices stay saved when you leave and come back.',
          { target: '.panel-layout-options, #ruleset-panel-host', require: 'campaign' },
        ),
      ],
    },
    manage: {
      title: 'Manage and resume campaigns',
      summary: 'Reopen, recover, export and archive your adventures.',
      time: '2–3 min',
      route: 'home',
      steps: [
        step(
          'Return to your adventure',
          'Welcome back! Home keeps your saved adventures and recent activity together. Open a campaign and we’ll continue where you left it. We’re resuming, not starting the adventure over.',
          {
            target: '#home-collections-title',
            ready: 'campaign',
            waiting: 'Open a saved campaign yourself, or skip this step.',
          },
        ),
        step(
          'Recover an interrupted reply',
          'A little interruption doesn’t have to end our adventure. Use the recovery controls shown with the response. Saved rolls and committed actions stay saved. Check the status before choosing your next action.',
          { target: '#chronology', require: 'campaign' },
        ),
        step(
          'Find export and recovery',
          'Let me show you where the backups live. Campaign data in Settings has export and recovery controls for your selected campaign. Export saves a backup file. Looking at the controls won’t change anything.',
          { target: '#export-campaign-btn', action: ['campaign-data', 'Open Campaign data'] },
        ),
        step(
          'Archive when you want to tidy up',
          'Making room for a new adventure? Archive keeps an item available to restore. Permanent deletion is separate and irreversible. There’s no need to archive, export or delete anything just to finish this lesson.',
          { target: '#settings-panel-campaign-data', action: ['campaign-data', 'Open Campaign data'] },
        ),
      ],
    },
  };
  const interviewOrder = [
    'ruleset',
    'setting',
    'plan',
    'ruleset_contribution',
    'setting_contribution',
    'plan_contribution',
    'name',
    'participants',
    'boundaries_preferences',
    'specific_requests',
    'review',
  ];
  const mainLessons = ['home', 'connect', 'ready', 'play', 'combat', 'customize', 'builder', 'layout', 'manage'];
  /** @type {Record<string, string[]>} */
  const expressions = {
    home: ['welcome', 'point', 'point', 'sparkle', 'thumbs-up'],
    connect: ['thinking', 'reading', 'listening'],
    subscription: ['reassuring', 'listening', 'reading', 'thumbs-up'],
    claude: ['reassuring', 'listening', 'reading', 'thumbs-up'],
    api: ['thinking', 'presenting', 'shush', 'reading', 'thumbs-up'],
    local: ['thinking', 'presenting', 'reading', 'thumbs-up'],
    starter: ['presenting', 'warm-smile', 'listening', 'reassuring', 'sparkle'],
    ready: ['presenting', 'listening', 'warm-smile', 'sparkle'],
    play: ['welcome', 'reading', 'listening', 'reassuring', 'warm-smile'],
    combat: ['confident', 'reading', 'speaking', 'confident', 'thinking', 'thumbs-up'],
    customize: ['sparkle', 'thinking', 'presenting', 'speaking', 'reassuring', 'thumbs-up'],
    builder: ['sparkle', 'listening', 'reading', 'celebrating'],
    layout: ['presenting', 'speaking', 'point', 'presenting', 'warm-smile'],
    manage: ['welcome', 'reassuring', 'reading', 'listening'],
  };

  /** @param {TutorialOptions} options */
  function create(options) {
    const doc = options.document,
      win = /** @type {Window & typeof globalThis} */ (doc.defaultView);
    /** @type {(id: string) => any} */
    const node = (id) => doc.getElementById(id);
    /** @type {Storage | undefined} */
    let storage;
    try {
      storage = options.storage || win.localStorage;
    } catch {
      /* Memory-only preferences still work. */
    }
    const read = (/** @type {string} */ key) => {
      try {
        return JSON.parse(storage?.getItem(key) || 'null');
      } catch {
        return null;
      }
    };
    const saved = read(STORAGE_KEY),
      progress = /** @type {Record<string, LessonProgress>} */ ({});
    for (const [id, value] of Object.entries(saved?.lessons || {})) {
      if (Object.hasOwn(lessons, id) && ['in_progress', 'completed', 'skipped'].includes(value?.status)) {
        progress[id] = {
          status: value.status,
          index: Math.max(0, Math.min(Number.isInteger(value.index) ? value.index : 0, lessons[id].steps.length - 1)),
        };
      }
    }
    const legacy = read(LEGACY_KEY);
    const legacyKnown = ['completed', 'skipped', 'in_progress'].includes(legacy?.status);
    if (!progress.home && legacyKnown) progress.home = { status: legacy.status, index: 0 };
    let welcomeSeen = saved?.welcomeSeen === true || legacyKnown;
    let journey = ['connect', 'starter', 'ready', 'play'].includes(saved?.journey) ? saved.journey : null;
    let resumeId = Object.hasOwn(lessons, saved?.resumeId) ? saved.resumeId : null;
    let active = /** @type {ActiveLesson | null} */ (null),
      returnFocus = /** @type {Element | null} */ (null),
      frame = /** @type {number | null} */ (null),
      finished = /** @type {string | null} */ (null),
      signature = '',
      generation = 0;
    const overlay = node('home-tutorial');
    // The application's projections, plus whether a fight is on screen: the combat lesson waits
    // for the map rather than pointing at panels that are not there.
    /** @returns {JsonRecord} */
    const context = () => {
      const ctx = options.context();
      return { ...ctx, combatActive: Boolean(ctx.combatGuide && targetFor('[data-tactical-entity]')) };
    };
    const persist = () => {
      try {
        storage?.setItem(STORAGE_KEY, JSON.stringify({ welcomeSeen, journey, resumeId, lessons: progress }));
      } catch {
        /* No campaign data depends on tutorial persistence. */
      }
    };
    const visible = (/** @type {Element | null | undefined} */ el) =>
      Boolean(el && !el.closest('[hidden]') && el.getClientRects().length);
    const targetFor = (/** @type {string | undefined} */ selector) =>
      selector ? [...doc.querySelectorAll(selector)].find(visible) : null;
    function saveActive() {
      if (active) progress[active.id] = { status: 'in_progress', index: active.index };
      persist();
    }
    function hideGuide() {
      overlay.hidden = true;
      overlay.setAttribute('aria-hidden', 'true');
      doc.body.append(overlay);
    }
    function pause(status = 'in_progress') {
      if (!active) return;
      progress[active.id] = { status, index: active.index };
      active = null;
      generation += 1;
      persist();
      hideGuide();
      if (returnFocus?.isConnected && visible(returnFocus)) returnFocus.focus();
      updateOffers();
    }
    /** @param {string | undefined} route */
    async function navigate(route) {
      if (!route) return;
      try {
        await options.navigate(route);
      } catch {
        node('tutorial-waiting').textContent = 'That page could not open. Open it yourself or pause and try again.';
      }
      schedule();
    }
    /** @param {string} id */
    async function start(id, { restart = false } = {}) {
      if (!Object.hasOwn(lessons, id)) return;
      // The adventure this lesson is about can have been deleted since: Ready campaigns are always there.
      if (id === 'starter') {
        await options.readStarters?.();
        if (!context().starter) {
          if (journey === 'starter') journey = 'ready';
          id = 'ready';
        }
      }
      saveActive();
      const selectedGeneration = ++generation;
      returnFocus = doc.activeElement;
      for (const dialog of /** @type {NodeListOf<HTMLDialogElement>} */ (doc.querySelectorAll('dialog[open]'))) {
        if (dialog.id.startsWith('tutorial-')) dialog.close();
      }
      const previous = progress[id];
      active = { id, index: !restart && previous?.status === 'in_progress' ? previous.index : 0 };
      resumeId = id;
      welcomeSeen = true;
      signature = '';
      saveActive();
      await navigate(lessons[id].route);
      if (selectedGeneration === generation && active) render(true);
    }
    /** With a campaign open, the guided start has no adventure left to choose, however the player got there. */
    function moveOnToPlay() {
      if (!['starter', 'ready'].includes(journey) || !context().campaign) return;
      if (!active && resumeId === journey) resumeId = 'play';
      journey = 'play';
      persist();
    }
    function complete() {
      const finishing = /** @type {ActiveLesson} */ (active);
      const id = finishing.id;
      progress[id] = { status: 'completed', index: finishing.index };
      active = null;
      hideGuide();
      finished = id;
      const connectionDone = id === 'connect' || lessons[id].connection;
      if (journey === 'connect' && connectionDone && context().modelReady) {
        journey = firstAdventure();
        progress.connect = { status: 'completed', index: lessons.connect.steps.length - 1 };
      }
      moveOnToPlay();
      if (journey === 'play' && id === 'play') journey = null;
      resumeId = journey;
      persist();
      node('tutorial-finished-title').textContent = lessons[id].title;
      node('tutorial-finished-copy').textContent =
        journey === 'ready' || journey === 'starter'
          ? 'There we go! Now comes the fun part: choosing our adventure and meeting your party.'
          : journey === 'play'
            ? 'Our campaign has its own saved home now. I can show you how to play our first scene whenever you’re ready.'
            : journey === 'connect'
              ? 'A little setup can wait. Come back when you’re ready, and I’ll help you finish connecting.'
              : id === 'play'
                ? 'And that’s how we talk! I can’t wait to see what you try. If you need me to show you anything again, come find me in Tutorials.'
                : id === 'builder'
                  ? 'I’m looking forward to seeing what you make. Bring your ideas, and we’ll find them a home in a game.'
                  : 'That’s our little tour of this bit! You can replay it or pick another lesson whenever you like. I’ll be here.';
      node('tutorial-continue-btn').hidden = !journey;
      node('tutorial-continue-btn').textContent =
        journey === 'connect'
          ? 'Continue AI setup'
          : journey === 'ready' || journey === 'starter'
            ? 'Choose an adventure'
            : 'Play your first scene';
      node('tutorial-finished').showModal();
      updateOffers();
    }
    /** @param {string[]} [alreadyDone]  earlier steps the player had already done, to name on the next one */
    function advance(alreadyDone = []) {
      if (!active) return;
      if (active.index === lessons[active.id].steps.length - 1) {
        complete();
        return;
      }
      active.index += 1;
      active.reviewing = false;
      active.alreadyDone = alreadyDone;
      signature = '';
      saveActive();
      render(true);
    }
    function back() {
      if (!active || !active.index) return;
      active.index -= 1;
      active.reviewing = true;
      signature = '';
      saveActive();
      render(true);
    }
    function render(focus = false) {
      if (!active) return;
      const item = lessons[active.id],
        current = item.steps[active.index],
        ctx = context();
      // Readiness comes from current application projections, never a saved tutorial flag.
      const satisfied = current.ready
        ? Boolean(ctx[current.ready])
        : current.interviewUntil
          ? ctx.interview && interviewOrder.indexOf(ctx.interviewStep) > interviewOrder.indexOf(current.interviewUntil)
          : false;
      if (!active.reviewing && satisfied) {
        // Say which steps were already done instead of jumping the count silently.
        advance([...(active.alreadyDone || []), current.title]);
        return;
      }
      const admitted = !current.require || ctx[current.require];
      const otherwise = current.otherwise && !ctx[current.otherwise.without] ? current.otherwise : null;
      const target = admitted && !otherwise ? targetFor(current.target) : null;
      const modal = [...doc.querySelectorAll('dialog[open]')].find((el) => !el.id.startsWith('tutorial-'));
      const parent = modal || doc.body;
      if (overlay.parentElement !== parent) parent.append(overlay);
      overlay.hidden = false;
      overlay.setAttribute('aria-hidden', 'false');
      const actionShown = Boolean(
        !otherwise &&
        current.action &&
        !routeOpen(current.action[0]) &&
        !(current.actionUnless && ctx[current.actionUnless]),
      );
      const nextSignature = JSON.stringify([
        active.id,
        active.index,
        admitted,
        Boolean(target),
        satisfied,
        actionShown,
        Boolean(otherwise),
      ]);
      if (nextSignature !== signature) {
        signature = nextSignature;
        // The count never wraps on its own: "3 / 4" stays together.
        const count = doc.createElement('span');
        count.className = 'tutorial-step-count';
        count.textContent = active.index + 1 + ' / ' + item.steps.length;
        node('tutorial-step').replaceChildren(item.title + ' · ', count);
        node('tutorial-title').textContent = current.title;
        node('tutorial-copy').textContent = otherwise?.copy || current.copy;
        const waits = Boolean(
          ((current.ready || current.interviewUntil) && !satisfied) ||
          current.event ||
          current.click ||
          current.change ||
          !admitted,
        );
        const already = active.alreadyDone?.length ? `Already done: ${active.alreadyDone.join('; ')}. ` : '';
        node('tutorial-waiting').textContent =
          already +
          (!admitted
            ? current.require === 'combatActive'
              ? 'This step needs a fight on screen. It continues when the combat map appears; you can also pause or skip it.'
              : 'Return to the relevant campaign or chat to continue. You can also pause or skip this step.'
            : otherwise
              ? ''
              : current.waiting || (waits ? 'Take your time. Try the highlighted control, or choose Skip step.' : ''));
        node('tutorial-next-btn').disabled = waits;
        node('tutorial-next-btn').textContent = active.index === item.steps.length - 1 ? 'Finish' : 'Next';
        node('tutorial-back-btn').disabled = active.index === 0;
        node('tutorial-skip-step-btn').hidden = !waits;
        // No "Open Models" while Models is already open.
        node('tutorial-action-btn').hidden = !actionShown;
        node('tutorial-action-btn').textContent = current.action?.[1] || '';
        const routes = node('tutorial-routes');
        routes.replaceChildren();
        for (const [id, label] of current.routes || []) {
          const button = doc.createElement('button');
          button.type = 'button';
          button.className = 'btn btn-secondary';
          button.textContent = label;
          button.addEventListener('click', () => void start(id));
          routes.append(button);
        }
        if (otherwise) {
          const button = doc.createElement('button');
          button.type = 'button';
          button.className = 'btn btn-secondary';
          button.textContent = otherwise.back;
          button.addEventListener('click', back);
          routes.append(button);
        }
        if (focus) node('tutorial-title').focus({ preventScroll: true });
      }
      position(target);
    }
    // Whether the page a step's button would open is the one already on screen.
    /** @param {string} route */
    function routeOpen(route) {
      const settings = node('settings-overlay');
      const tab = settings && !settings.hidden ? doc.querySelector('.settings-tab.active')?.dataset.settingsTab : null;
      if (route === 'models' || route === 'campaign-data') return tab === route;
      if (route === 'accounts') return tab === 'accounts' && visible(node('account-view-chatgpt'));
      if (route === 'claude') return tab === 'accounts' && visible(node('account-view-claude'));
      if (route === 'starter') return visible(node('home-starters'));
      if (route === 'ready') return Boolean(node('ready-campaign-dialog')?.open);
      return false;
    }
    // Where the guide may sit, scored by what it would cover. It must never cover its target, and
    // it keeps clear of other controls the player may need and of the newest story text; nearer the
    // target is better. The guide is Sylvia and her card side by side, so both are measured.
    /** @param {any} target */
    function position(target) {
      const guide = node('tutorial-guide'),
        sprite = node('tutorial-sylvia'),
        card = guide.querySelector('.tutorial-card'),
        light = node('tutorial-spotlight');
      const margin = 14,
        gap = 18,
        width = win.innerWidth,
        height = win.innerHeight;
      light.hidden = !target;
      overlay.dataset.mode = target ? 'target' : 'intro';
      const rect = target?.getBoundingClientRect();
      if (rect)
        Object.assign(light.style, {
          left: rect.left - 5 + 'px',
          top: rect.top - 5 + 'px',
          width: rect.width + 10 + 'px',
          height: rect.height + 10 + 'px',
        });
      /** @typedef {{ left: number, top: number, right: number, bottom: number }} Box */
      // The guide's shape for each layout: its size, and Sylvia's and the card's boxes inside it.
      /** @type {Record<string, { width: number, height: number, parts: Box[] }>} */
      const shapes = {};
      for (const layout of ['center', 'right', 'left']) {
        guide.dataset.placement = layout;
        const outer = guide.getBoundingClientRect();
        const parts = [sprite, card]
          .filter((part) => part && part.getClientRects().length)
          .map((part) => {
            const box = part.getBoundingClientRect();
            return {
              left: box.left - outer.left,
              top: box.top - outer.top,
              right: box.right - outer.left,
              bottom: box.bottom - outer.top,
            };
          });
        shapes[layout] = { width: outer.width, height: outer.height, parts };
      }
      // What the guide should keep clear of.
      const modal = overlay.parentElement?.matches?.('dialog[open]') ? overlay.parentElement : null;
      const scope = modal || doc.body;
      /** @type {Box[]} */
      const controls = [...scope.querySelectorAll('button, a[href], input, select, textarea, summary, [role="button"]')]
        .filter((element) => !overlay.contains(element) && !target?.contains(element) && visible(element))
        .map((element) => element.getBoundingClientRect())
        .filter((box) => box.width > 0 && box.height > 0 && box.bottom > 0 && box.top < height);
      const story = node('chronology');
      const storyBox = story && visible(story) && !modal ? story.getBoundingClientRect() : null;
      // The newest story text: the lower half of Story, where replies arrive.
      const newest = storyBox
        ? {
            left: storyBox.left,
            right: storyBox.right,
            top: storyBox.top + storyBox.height / 2,
            bottom: storyBox.bottom,
          }
        : null;
      const overlap = (/** @type {Box} */ a, /** @type {Box} */ b) =>
        Math.max(0, Math.min(a.right, b.right) - Math.max(a.left, b.left)) *
        Math.max(0, Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top));
      const clampX = (/** @type {number} */ x, /** @type {number} */ w) =>
        Math.max(margin, Math.min(x, width - w - margin));
      const clampY = (/** @type {number} */ y, /** @type {number} */ h) =>
        Math.max(margin, Math.min(y, height - h - margin));
      /** @type {{ placement: string, layout: string, left: number, top: number }[]} */
      const candidates = [];
      const add = (
        /** @type {string} */ placement,
        /** @type {string} */ layout,
        /** @type {number} */ x,
        /** @type {number} */ y,
      ) => {
        const shape = shapes[layout];
        candidates.push({ placement, layout, left: clampX(x, shape.width), top: clampY(y, shape.height) });
      };
      if (rect) {
        const r = shapes.right,
          l = shapes.left,
          c = shapes.center;
        for (const y of [rect.top, rect.bottom - r.height, rect.top + rect.height / 2 - r.height / 2]) {
          add('right', 'right', rect.right + gap, y);
          add('left', 'left', rect.left - l.width - gap, y);
        }
        for (const x of [rect.left, rect.right - c.width, rect.left + rect.width / 2 - c.width / 2]) {
          add('below', 'left', x, rect.bottom + gap);
          add('above', 'left', x, rect.top - c.height - gap);
        }
      }
      // Corners of the window, and of Story when it is on screen (its older text, away from the newest).
      for (const layout of ['center', 'left']) {
        const shape = shapes[layout];
        add('corner', layout, width - shape.width - margin, height - shape.height - margin);
        add('corner', layout, margin, height - shape.height - margin);
        add('corner', layout, width - shape.width - margin, margin);
        if (storyBox) {
          add('corner', layout, storyBox.right - shape.width - margin, storyBox.top + margin);
          add('corner', layout, storyBox.left + margin, storyBox.top + margin);
        }
      }
      if (!rect) add('center', 'center', (width - shapes.center.width) / 2, height - shapes.center.height - margin);
      const middle = rect ? { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 } : null;
      let best = candidates[0],
        bestScore = Infinity;
      for (const candidate of candidates) {
        const parts = shapes[candidate.layout].parts.map((part) => ({
          left: candidate.left + part.left,
          top: candidate.top + part.top,
          right: candidate.left + part.right,
          bottom: candidate.top + part.bottom,
        }));
        let score = 0;
        for (const part of parts) {
          if (rect) score += overlap(part, rect) * 100;
          for (const control of controls) if (overlap(part, control) > 0) score += 20000;
          if (newest) score += overlap(part, newest);
        }
        if (middle) {
          const shape = shapes[candidate.layout];
          score +=
            Math.hypot(candidate.left + shape.width / 2 - middle.x, candidate.top + shape.height / 2 - middle.y) * 20;
        } else if (candidate.placement === 'center') score -= 1;
        if (score < bestScore) {
          best = candidate;
          bestScore = score;
        }
      }
      guide.dataset.placement = best.layout;
      guide.style.left = best.left + 'px';
      guide.style.top = best.top + 'px';
      const shown = /** @type {ActiveLesson} */ (active);
      let expression = expressions[shown.id][shown.index];
      if (expression === 'point')
        expression =
          best.placement === 'right'
            ? 'point-left-full'
            : best.placement === 'left'
              ? 'point-right-full'
              : 'presenting';
      sprite.src = 'assets/tutorial/sylvia-' + expression + '.png';
    }
    function schedule() {
      if (frame !== null) return;
      frame = win.requestAnimationFrame(() => {
        frame = null;
        render();
        updateOffers();
      });
    }
    /** @param {string} event @param {string | null} [sessionId] */
    function notify(event, sessionId = null) {
      if (!active) return;
      const current = lessons[active.id].steps[active.index],
        ctx = context();
      if (current.require && !ctx[current.require]) return;
      if (sessionId && sessionId !== ctx.sessionId) return;
      if (current.event === event) advance();
      else schedule();
    }
    function updateOffers() {
      moveOnToPlay();
      const ctx = context();
      for (const button of doc.querySelectorAll('[data-tutorial-offer]')) {
        const required = button.dataset.tutorialRequire;
        button.hidden =
          Boolean(required && !ctx[required]) ||
          Boolean(
            button.dataset.tutorialSuggest &&
            progress[/** @type {string} */ (button.dataset.tutorialOffer)]?.status === 'completed',
          );
      }
      const resumable = Object.entries(progress).find(([, value]) => value.status === 'in_progress');
      const resume = node('tutorial-resume-btn');
      resume.hidden = !journey && !resumable;
      const id = resumableLesson() || journey || resumable?.[0],
        text = id ? 'Resume: ' + lessons[id].title : '';
      if (resume.textContent !== text) resume.textContent = text;
    }
    function resumableLesson() {
      return resumeId && progress[resumeId]?.status === 'in_progress' ? resumeId : null;
    }
    function hub() {
      pause();
      const list = node('tutorial-lesson-list');
      list.replaceChildren();
      const shown = mainLessons.flatMap((id) => (id === 'ready' && context().starter ? ['starter', id] : [id]));
      for (const id of [...shown, 'subscription', 'claude', 'api', 'local']) {
        const item = lessons[id],
          row = doc.createElement('li'),
          button = doc.createElement('button');
        button.type = 'button';
        button.className = 'tutorial-lesson';
        const title = doc.createElement('strong'),
          detail = doc.createElement('span'),
          status = doc.createElement('small');
        title.textContent = item.title;
        detail.textContent = item.summary;
        status.textContent =
          item.time +
          ' · ' +
          (progress[id]?.status === 'completed'
            ? 'Completed · Replay'
            : progress[id]?.status === 'in_progress'
              ? 'In progress · Resume'
              : progress[id]?.status === 'skipped'
                ? 'Skipped · Start again'
                : 'Start lesson');
        button.append(title, detail, status);
        button.addEventListener('click', () => void start(id));
        row.append(button);
        list.append(row);
      }
      node('tutorial-hub').showModal();
    }
    function maybeWelcome() {
      updateOffers();
      if (
        welcomeSeen ||
        active ||
        context().view !== 'home' ||
        !context().loaded ||
        doc.querySelector('dialog[open]') ||
        !node('settings-overlay').hidden
      )
        return;
      if (context().hasContent) {
        welcomeSeen = true;
        persist();
        return;
      }
      node('tutorial-welcome').showModal();
    }
    /** The lesson that gets a new player into a story: an adventure marked for them, or Ready campaigns. */
    function firstAdventure() {
      return context().starter ? 'starter' : 'ready';
    }
    async function beginJourney() {
      welcomeSeen = true;
      if (context().modelReady) await options.readStarters?.();
      journey = context().modelReady ? firstAdventure() : 'connect';
      persist();
      await start(journey);
    }
    node('tutorial-next-btn').addEventListener('click', () => {
      if (!node('tutorial-next-btn').disabled) advance();
    });
    node('tutorial-skip-step-btn').addEventListener('click', () => advance());
    node('tutorial-back-btn').addEventListener('click', back);
    node('tutorial-pause-btn').addEventListener('click', () => pause());
    node('tutorial-skip-btn').addEventListener('click', () => {
      journey = null;
      pause('skipped');
    });
    node('tutorial-action-btn').addEventListener('click', () => {
      if (active) void navigate(lessons[active.id].steps[active.index].action?.[0]);
    });
    doc.addEventListener('click', (/** @type {any} */ event) => {
      const offer = event.target.closest('[data-tutorial-offer]');
      if (offer) {
        void start(offer.dataset.tutorialOffer);
        return;
      }
      if (!active || event.target.closest('#home-tutorial')) return;
      const current = lessons[active.id].steps[active.index];
      if (current.click && event.target.closest(current.click) && (!current.require || context()[current.require]))
        advance();
      schedule();
    });
    doc.addEventListener('change', (/** @type {any} */ event) => {
      if (!active) return;
      const current = lessons[active.id].steps[active.index];
      if (current.change && event.target.matches(current.change) && !event.target.disabled) advance();
      schedule();
    });
    doc.addEventListener('keydown', (event) => {
      if (active && event.key === 'Escape') {
        event.preventDefault();
        event.stopImmediatePropagation();
        pause();
      }
    });
    for (const id of ['home-tutorials-btn', 'settings-tutorials-btn', 'session-tutorials-btn'])
      node(id).addEventListener('click', hub);
    node('replay-home-tutorial-btn').addEventListener('click', () => void start('home', { restart: true }));
    node('tutorial-hub-close').addEventListener('click', () => node('tutorial-hub').close());
    node('tutorial-welcome-play').addEventListener('click', () => void beginJourney());
    node('home-get-started-btn').addEventListener('click', () => void beginJourney());
    node('tutorial-welcome-connect').addEventListener('click', () => {
      welcomeSeen = true;
      journey = null;
      persist();
      void start('connect');
    });
    const dismissWelcome = () => {
      welcomeSeen = true;
      persist();
      node('tutorial-welcome').close();
    };
    node('tutorial-welcome-explore').addEventListener('click', dismissWelcome);
    node('tutorial-welcome').addEventListener('cancel', dismissWelcome);
    node('tutorial-finished-close').addEventListener('click', () => node('tutorial-finished').close());
    node('tutorial-finished-hub').addEventListener('click', () => {
      node('tutorial-finished').close();
      hub();
    });
    node('tutorial-replay-btn').addEventListener(
      'click',
      () => void start(/** @type {string} */ (finished), { restart: true }),
    );
    node('tutorial-continue-btn').addEventListener('click', () => {
      if (journey) void start(journey);
    });
    node('tutorial-resume-btn').addEventListener('click', () => {
      const id =
        resumableLesson() ||
        journey ||
        Object.entries(progress).find(([, value]) => value.status === 'in_progress')?.[0];
      if (id) void start(id);
    });
    win.addEventListener('resize', schedule);
    doc.addEventListener('scroll', schedule, true);
    const observer = new win.MutationObserver((records) => {
      if (
        records.some(
          (/** @type {{ target: any }} */ record) =>
            !record.target.closest?.(
              '#home-tutorial, #tutorial-hub, #tutorial-welcome, #tutorial-finished, .tutorial-entry',
            ),
        )
      )
        schedule();
    });
    observer.observe(doc.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['hidden', 'open', 'disabled', 'class'],
    });
    persist();
    updateOffers();
    return { start, pause, hub, notify, maybeWelcome, refresh: schedule };
  }
  root.SylviaTutorials = {
    create,
    lessons,
    mainLessons,
    expressions,
    STORAGE_KEY,
    supportsCombat: (/** @type {unknown} */ ruleset) => ruleset === 'sylvia.srd-lite.bg3',
  };
  if (typeof module !== 'undefined') module.exports = root.SylviaTutorials;
})(typeof window === 'undefined' ? globalThis : window);
