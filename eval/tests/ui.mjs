import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { runInNewContext } from 'node:vm'
const code = readFileSync(new URL('../web/eval.js',import.meta.url),'utf8')
const {totals,diff,esc}=runInNewContext(code.slice(0,code.indexOf('function verdict('))+'\n;({totals,diff,esc})',{document:{querySelector:()=>null}})
const trial = (kind,input=12) => ({
 verdict:{kind},elapsed_ms:3200,tool_calls:1,turns:[{usage:{input_tokens:input,output_tokens:3}}]
})
test('unknown and execution errors stay out of the pass denominator',()=>{
 const t=totals([trial('passed'),trial('failed'),trial('unknown'),trial('error')])
 assert.equal(t.rate,50)
 assert.equal(t.errors,2)
 assert.equal(t.tokens,null)
 assert.equal(totals([trial('unknown')]).rate,null)
})
test('unknown usage remains unknown and changes require valid pairs',()=>{
 assert.equal(totals([trial('passed',null)]).tokens,null)
 assert.equal(totals([trial('passed'),trial('failed')]).tokens,30)
 assert.equal(diff([trial('passed'),trial('error')]),'—')
 assert.equal(diff([trial('failed'),trial('passed')]),'提升')
 assert.equal(diff([trial('passed'),trial('failed')]),'退化')
 assert.equal(esc('<b>"&'), '&lt;b&gt;&quot;&amp;')
})
