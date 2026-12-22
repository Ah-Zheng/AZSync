import {write} from './adapter.mjs'
try { await write(...process.argv.slice(2)) }
catch(e) { if(e.message!=='stale') throw e; process.exitCode=10 }
