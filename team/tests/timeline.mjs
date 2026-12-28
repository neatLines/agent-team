import {test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {runInNewContext} from 'node:vm'
const s=readFileSync(new URL('../web/team.js',import.meta.url),'utf8')
test('requests stay in place, unfinished replies stay live, final replies appear once at completion',()=>{
 const box={querySelectorAll:()=>[]}
 const a={id:5,target:'A',message:'first',state:'running'}
 const b={id:6,target:'B',message:'second',state:'done'}
 const turns=[a,b,{...b,answer:true,stamp:12,reply:'report'}]
 const context={box,turns,room:()=>({}),$:()=>box,user:String,stamp:String,esc:String,avatar:()=>'',renderMarkdown:String,btn:()=>'',more:false,paintLive(){}}
 runInNewContext(s.slice(s.indexOf('function messageView'),s.indexOf('function taskCard'))+'feed()',context)
 assert.match(box.innerHTML,/first.*second.*report.*回复中/s)
 turns.push({...a,answer:true,stamp:15,reply:'summary',state:'done'})
 runInNewContext('feed()',context)
 assert.match(box.innerHTML,/first.*second.*report.*<small>15<\/small>.*summary/s)
 assert.doesNotMatch(box.innerHTML,/回复中|Session /)
 assert.equal(box.innerHTML.match(/reply-5/g).length,1)
})

test('announcements stay on the timeline with a display-only receipt',()=>{
 const context={user:String,stamp:String,avatar:()=>'',renderMarkdown:String}
 const code=s.slice(s.indexOf('function messageView'),s.indexOf('function replyView'))
 const html=runInNewContext(code+"messageView({id:8,sender:'A',target:'A',message:'Ready',state:'notice'})",context)
 assert.match(html,/Ready.*群公告 · 仅在时间线展示/s)
 assert.doesNotMatch(html,/排队|已追加|回复中/)
})
