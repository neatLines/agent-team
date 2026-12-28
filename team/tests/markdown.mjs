import {test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {runInNewContext} from 'node:vm'
const read=file=>readFileSync(new URL('../web/'+file,import.meta.url),'utf8')
const js=read('team.js')
const ctx={}
runInNewContext(read('vendor/markdown-it.min.js'),ctx)
const render=runInNewContext(js.slice(js.indexOf('const esc='),js.indexOf('const icons='))+'\nrenderMarkdown',ctx)
test('agent text supports tables, lists, quotes and incomplete streamed fences',()=>{
 const html=render('# 进度\n\n> **完成**\n\n- `code`\n\n|项|值|\n|---|---|\n|A|1|\n\n~~~js\na < b')
 for(const fragment of ['<h1>进度','<blockquote>','<strong>完成','<li>','<code>code','<table>','<td>A','a &lt; b','</pre>'])assert.ok(html.includes(fragment),fragment)
})
test('only web links are active, no embedded resources or raw HTML',()=>{
 const html=render('<script>alert(1)</script>\n\n![x](https://example.org/i) [a](javascript:alert(1)) [b](data:text/html,x) [c](/api/board) [d](https://example.org)')
 assert.doesNotMatch(html,/<script|<img|href="(?!https?:)/i)
 assert.match(html,/href="https:\/\/example.org/)
 assert.match(html,/rel="noopener noreferrer"/)
})
