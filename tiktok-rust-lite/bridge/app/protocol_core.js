'use strict';

// Public protocol barrel re-exporting cohesive domain modules from ./protocol/*.
// All provenance comments and runtime behavior live unchanged in the split modules.
const streamAudio = require('./protocol/stream_audio.js');
const sceneVisual = require('./protocol/scene_visual.js');
const boostFeed = require('./protocol/boost_feed.js');
const ipcBrowser = require('./protocol/ipc_browser.js');

module.exports = {
  ...streamAudio,
  ...sceneVisual,
  ...boostFeed,
  ...ipcBrowser,
};
