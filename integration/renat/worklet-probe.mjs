// Use Node 24's TS support to load the actual Renat parser and worklet source.
// Produce a local offline-browser audition page. No changes to partner source.
import fs from 'node:fs/promises';
import path from 'node:path';
import {pathToFileURL} from 'node:url';
const [checkout, expression, output] = process.argv.slice(2);
const source = path.join(checkout,'app/src');
const {parseExpr} = await import(pathToFileURL(path.resolve(source,'model/expr.ts')));
const {EXPR_VOICE_WORKLET} = await import(pathToFileURL(path.resolve(source,'worklets/cw-expr-voice.ts')));
const p = parseExpr(await fs.readFile(expression,'utf8'));
if (!p.ok) throw Error(p.error);
const prog = {ast:p.ast,sets:p.sets,n:p.names.length,d:p.delays};
const data = Buffer.from(EXPR_VOICE_WORKLET).toString('base64');
await fs.writeFile(output,`<!doctype html><pre id="result">pending</pre><script type="module">
try {
const ctx = new OfflineAudioContext(1,4096,48000);
await ctx.audioWorklet.addModule('data:text/javascript;base64,${data}');
const voice = new AudioWorkletNode(ctx,'cw-expr-voice',{processorOptions:{prog:${JSON.stringify(prog)}},numberOfInputs:0,numberOfOutputs:1,outputChannelCount:[1]});
voice.parameters.get('x').value=440;
voice.parameters.get('level').value=.12;
voice.connect(ctx.destination);
const rendered=await ctx.startRendering();
document.getElementById('result').textContent=JSON.stringify(Array.from(rendered.getChannelData(0)));
} catch(e){document.getElementById('result').textContent=String(e);}
</script>`,{flag:'wx'});
