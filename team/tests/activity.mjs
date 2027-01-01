import {test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {runInNewContext} from 'node:vm'
const source=readFileSync(new URL('../web/team.js',import.meta.url),'utf8')
test('activity stream merges by session and request, drops evicted rows and resets after reconnect',()=>{
 let stream,now=100,notifications=0
 const view=runInNewContext(source.slice(source.indexOf('let activities=[]'))+'\n;()=>activities',{
   $:()=>null,EventSource:class{constructor(){stream=this} addEventListener(name,fn){this[name]=fn}},
   performance:{now:()=>now},setInterval(){},tab:'tasks',modal:{open:false},db:{staff:{}},notify(){notifications++}
 })
 const a={session:1,request:'a',agent:'team-a',status:'pending',elapsed_ms:50}
 const b={...a,session:2,status:'done'}
 const event=data=>({data:JSON.stringify(data)})
 stream.onmessage(event([a,b]))
 now+=200
 stream.patch(event({rows:[{...a,status:'done',elapsed_ms:250}]}))
 assert.equal(notifications,1)
 assert.equal(view()[0].elapsed_ms,250)
 assert.equal(view()[1].session,2)
 const c={...a,request:'c'}
 stream.patch(event({order:[[1,'c'],[1,'a']],rows:[c]}))
 assert.equal(view()[0].request,'c')
 assert.equal(view()[1].status,'done')
 stream.onmessage(event([b]))
 assert.equal(view().length,1)
 assert.equal(view()[0].session,2)
 stream.patch(event({order:[],rows:[]}))
 assert.equal(view().length,0)
})
test('control buttons keep the original input when a newer reply starts',()=>{
 const view=runInNewContext(source.slice(source.indexOf('const stopButton='),source.indexOf('function paintLive('))+'\n;stopButton',{btn:(act,_name,_k,_cl,id)=>act+'='+id+' '})
 assert.equal(view({session:7,request:'turn/29',status:'pending'}),'pause=7/29 stop=7/29 ')
 assert.equal(view({session:7,request:'turn/30',status:'paused'}),'resume=7/30 stop=7/30 ')
 assert.equal(view({session:7,request:'turn/29',status:'cancelled'}),'')
})
test('only a recovery failure offers reset, without concealing unknown or cancelled outcomes',()=>{
 const reply=runInNewContext(source.slice(source.indexOf("function replyView(t)"),source.indexOf("function replyView(t)")+source.slice(source.indexOf("function replyView(t)")).indexOf("\n}")+2)+'\n;replyView',{
  room:()=>({archived:false}),avatar:()=>'',user:()=>'',stamp:()=>'',renderMarkdown:v=>v,btn:(act,_l,_k,_cl,id)=>act+id
 })
 const item={id:15,target:'a',session:1,failed:true,answer:true}
 assert.match(reply({...item,state:'recovery_required'}),/resetContext1\/15/)
 assert.doesNotMatch(reply({...item,state:'cancelled'}),/resetContext/)
 assert.match(reply({...item,state:'cancelled'}),/已停止/)
 assert.match(reply({...item,state:'unknown'}),/执行结果未知/)
 const network=reply({...item,state:'model_transport'})
 assert.match(network,/模型连接中断/)
 assert.match(network,/继续发送/)
 assert.doesNotMatch(network,/resetContext|执行结果未知/)
})
