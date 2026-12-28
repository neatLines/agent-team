import {test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {runInNewContext} from 'node:vm'
const source=readFileSync(new URL('../web/team.js',import.meta.url),'utf8')
test('only an explicit Control+Enter sends, including while a response is pending',()=>{
 let handler,sent=0
 runInNewContext(source.slice(source.indexOf("document.addEventListener('keydown'"),source.indexOf("async function submit(")),{
 document:{addEventListener:(_,fn)=>handler=fn},$:()=>({requestSubmit:()=>sent++}),busy:false,room:()=>({pending:true})})
 const key=opts=>handler({key:'Enter',target:{id:'text'},preventDefault(){},...opts})
 for(const opts of [{},{shiftKey:true},{metaKey:true},{ctrlKey:true,isComposing:true},{ctrlKey:true,repeat:true},{ctrlKey:true,shiftKey:true},{ctrlKey:true,target:{id:'search'}}])key(opts)
 assert.equal(sent,0)
 key({ctrlKey:true})
 assert.equal(sent,1)
})
