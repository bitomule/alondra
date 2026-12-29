import assert from 'node:assert/strict';
import test from 'node:test';
import { fixture, method } from './codex-session-fixture.mjs';

// spec: host-state/host-state/codex-host-reports-its-state [unit]
test('a Codex host reports its state as an input opens a turn, the turn completes and the process exits',async(t)=>{
  const f=fixture(t);const input='00000000-0000-4000-8000-000000000091';
  f.session.offer(input,'Reported input');await f.next(method('turn/completed'));
  const states=()=>f.events.filter((event)=>event.type==='host_state');
  assert(states().some((state)=>state.native==='running'&&state.turn_open&&state.offered_inputs.includes(input)),'an offered input is a turn the host reports open');
  const completed=f.events.findIndex(method('turn/completed'));
  assert.deepEqual(f.events.slice(completed).find((event)=>event.type==='host_state'),{type:'host_state',turn_open:false,native:'running',outstanding_inputs:[],offered_inputs:[input],open_decisions:[],idle:true},'a completed turn leaves the host idle');
  f.session.close();await f.session.finished;
  assert.equal(f.session.state().native,'exited','an exit is said by process_exited, and by the next state asked for');
});
