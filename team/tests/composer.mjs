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

test('binary attachments are posted intact and plain messages still use JSON',async()=>{
 const requests=[]
 const {api,compose}=runInNewContext(
   source.slice(source.indexOf('async function api('),source.indexOf('function navigation('))+
   source.slice(source.indexOf('function compose('),source.indexOf("document.addEventListener('input'"))+
   '\n;({api,compose})',{FormData,fetch:(path,opts)=>{requests.push({path,...opts});return {ok:true,status:202}}})
 const bytes=new Uint8Array([80,75,3,4,0,255,13,10])
 const file=new File([bytes],'一季度 报表.xlsx')
 for(const files of [[file,file],[]]){
   const {path,payload}=compose(12,'@Ray 汇总',files)
   await api(path,payload)
 }
 const [binary,plain]=requests
 assert.equal(binary.path,'/api/rooms/12/attachments')
 assert.equal(binary.headers,undefined)
 assert.equal(binary.body.get('message'),'@Ray 汇总')
 assert.deepEqual(binary.body.getAll('file').map(f=>f.name),[file.name,file.name])
 assert.deepEqual(new Uint8Array(await binary.body.get('file').arrayBuffer()),bytes)
 assert.equal(plain.path,'/api/rooms/12/messages')
 assert.deepEqual(JSON.parse(plain.body),{message:'@Ray 汇总'})
 assert.throws(()=>compose(1,'',Array(9).fill(file)),/8/)
 assert.throws(()=>compose(1,'',[file,{size:32*1024*1024}]),/32/)
})
