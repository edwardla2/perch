import { test } from 'node:test';
import assert from 'node:assert/strict';
import { paneForTab, hasUnloadableTabs, clampRatio, stateChanged } from '../src/layout.js';
const state = { active:'a', left:'a', right:'b', ratio:50, workspace_saved:false, tabs:[{id:'a', unloaded:false},{id:'b', unloaded:false},{id:'c', unloaded:true}] };
test('labels both visible tabs only in split mode', () => {
  assert.equal(paneForTab(state,'a'),'left'); assert.equal(paneForTab(state,'b'),'right'); assert.equal(paneForTab(state,'c'),''); assert.equal(paneForTab({...state,right:null},'a'),'');
});
test('memory saver protects both visible panes', () => {
  assert.equal(hasUnloadableTabs(state),false); assert.equal(hasUnloadableTabs({...state,tabs:[...state.tabs,{id:'d',unloaded:false}]}),true);
});
test('without split only left pane is protected', () => assert.equal(hasUnloadableTabs({...state,right:null}),true));
test('split ratio is bounded and integer', () => {
  assert.equal(clampRatio(-10),25); assert.equal(clampRatio(101),75); assert.equal(clampRatio('53.6'),54); assert.equal(clampRatio('bad'),50); assert.equal(clampRatio(undefined),50);
});
test('pane or workspace change wakes toolbar polling', () => {
  for (const patch of [{active:'b'},{left:'c'},{right:null},{ratio:65},{workspace_saved:true}]) assert.equal(stateChanged(state,{...state,...patch}),true);
  assert.equal(stateChanged(state,{...state}),false); assert.equal(stateChanged(null,state),true);
});
test('native timing-only changes do not keep refresh loop busy', () => assert.equal(stateChanged(state,{...state,timings:{summon_ms:10}}),false));
