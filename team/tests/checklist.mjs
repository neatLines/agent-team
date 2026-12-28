import {test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {runInNewContext} from 'node:vm'

const source=readFileSync(new URL('../web/team.js',import.meta.url),'utf8')
test('board shows active groups and links back to chat without dispatching work',()=>{
 const main={classList:{remove(){}}}
 const db={rooms:[
  {id:9,checklist:[{stage:'blocked',title:'<img src=x>'}]},
  {id:8,archived:true,checklist:[{stage:'done',title:'archived'}]},
  {id:2,dm:true,checklist:[{stage:'todo',title:'private'}]}
 ]}
 const section=(from,to)=>source.slice(source.indexOf(from),source.indexOf(to,source.indexOf(from)))
 runInNewContext(section('const esc=', 'const md=')+section('const names=', 'let db,')+
  section('function taskCard(', 'function show(')+'page()',{
    main,db,boardId:0,tab:'tasks',navigation(){},label:()=> 'A'
  })
 assert.match(main.innerHTML,/data-act="open" data-id="9"/)
 assert.match(main.innerHTML,/有阻塞　1/)
 assert.match(main.innerHTML,/&lt;img/)
 assert.doesNotMatch(main.innerHTML,/archived|private|<img|data-act="action"/)
})

test('group selection scopes cards and errors without changing the active chat',()=>{
 const main={classList:{remove(){}}}
 const db={rooms:[
  {id:9,name:'A',checklist:[{stage:'running',title:'alpha'}]},
  {id:8,name:'B',checklist:[{stage:'running',title:'beta'}]},
  {id:7,name:'C',checklist:null}
 ]}
 const ctx={main,db,tab:'tasks',rid:9,boardId:9,navigation(){},label:r=>r.name}
 const render=()=>{
  runInNewContext(source.slice(source.indexOf('const esc='),source.indexOf('const md='))+
   source.slice(source.indexOf('const names='),source.indexOf('let db,'))+
   source.slice(source.indexOf('function taskCard('),source.indexOf('function show('))+'page()', {...ctx})
  return main.innerHTML
 }
 assert.match(render(),/alpha/)
 assert.doesNotMatch(render(),/beta|无法读取/)
 ctx.boardId=8
 assert.match(render(),/beta/)
 assert.doesNotMatch(render(),/alpha/)
 ctx.boardId=0
 assert.match(render(),/进行中　2/)
 assert.match(render(),/无法读取/)
 ctx.boardId=8
 db.rooms[1].archived=true
 assert.match(render(),/alpha/)
 assert.doesNotMatch(render(),/beta/)
})
