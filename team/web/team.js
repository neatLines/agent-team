const $=s=>document.querySelector(s)
const main=$('main'),modal=$('dialog')
const esc=x=>String(x??'').replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;').replaceAll("'","&#39;")
const md=globalThis.markdownit?.({html:false,breaks:true})
if(md){
 md.validateLink=url=>/^https?:\/\//i.test(url)
 md.renderer.rules.image=(tokens,i)=>esc(tokens[i].content)
 md.renderer.rules.link_open=(tokens,i,options,env,renderer)=>{
  tokens[i].attrSet('target','_blank')
  tokens[i].attrSet('rel','noopener noreferrer')
  return renderer.renderToken(tokens,i,options)
 }
 md.renderer.rules.table_open=()=>'<div class="md-table"><table>'
 md.renderer.rules.table_close=()=>'</table></div>'
}
function renderMarkdown(text){
 const source=String(text??'')
 try{if(md)return md.render(source)}catch{}
 return '<span style="white-space:pre-wrap">'+esc(source)+'</span>'
}
const icons={
 projects:'M2 6h8l2 2h10v12H2zM2 11h20',automation:'M13 2 5 14h6l-1 8 9-13h-7z',activity:'M2 12h5l3-9 4 18 3-9h5',
 chat:'M5 18 3 22l6-2a10 9 0 1 0-4-2 M8 10h8 M8 14h5',
 staff:'M16 21v-2a6 5 0 0 0-12 0v2 M14 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0 M17 4q6 3 0 6 M18 15q4 1 4 6',
 tasks:'M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2 M7 12l3 3 7-7',
 note:'M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14',
 plus:'M5 12h14 M12 5v14',back:'m15 5-7 7 7 7',close:'m6 6 12 12M6 18 18 6',
 search:'M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0m-2 5 6 6',
 panel:'M3 4h18v16H3z M14 4v16',spark:'M10 3q0 9 8 9-8 0-8 9 0-9-8-9 8 0 8-9z M19 2v6m-3-3h6',
 list:'M9 6h12M9 12h12M9 18h12M3 6h1m-1 6h1m-1 6h1',
 send:'M3 3l19 9-19 9 3-9z M6 12h16',pen:'M4 16 17 3l4 4L8 20l-5 1z M14 6l4 4',
 archive:'M3 4h18v5H3zM5 9v11h14V9m-9 4h4'
}
const icon=k=>`<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="${icons[k]}"/></svg>`
const btn=(action,label,k='',cl='',id='')=>`<button type="button" data-act="${action}" data-id="${id}" class="${cl}" title="${label}" aria-label="${label}">${k?icon(k):''}${cl.includes('square')?'':label}</button>`
function avatar(id,n=44){
 if(id==='group')return `<span class="avatar group" style="--size:${n}px">${icon('staff')}</span>`
 const i=({max:0,eva:1,leo:2})[id]??(3+parseInt(id.slice(-2),16)%4)
 const [bg,hair,shirt,skin]=[
 ['#dcd9ff','#292442','#7661ed','#ffcfaa'],['#ffded5','#813d32','#f38a67','#ffcfb7'],['#c6edea','#1e3545','#239b9d','#efb18d'],['#ffe7a6','#53312b','#df9041','#ffd5ad'],['#cfe3ff','#303452','#497adc','#b77758'],['#e9d4fd','#52375b','#aa62d7','#f6b58b'],['#d8efc4','#793d27','#569b65','#ffd2a8']][i]
 const glasses=i%3===0
 return `<span class="avatar" style="--size:${n}px"><svg viewBox="0 0 100 100">
 <path fill="${bg}" d="M0 0h100v100H0z"/>
 <path fill="${hair}" d="${i%2?'M17 86Q7 9 49 9T82 86Z':'M23 56Q8 13 36 15Q49 2 78 19L72 22Q88 31 76 59Z'}"/>
 <path fill="${shirt}" d="M10 103Q14 76 50 76T90 103"/>
 <path fill="${skin}" d="M41 65h18v13q-9 13-18 0z"/>
 <path fill="#a54b36" opacity=".25" d="M41 69h18v5q-9 8-18 0"/>
 <path fill="${skin}" d="M26 46C12 37 17 62 27 59Q31 74 50 75T74 59C84 62 89 37 74 46L72 30Q45 33 41 23L26 36Z"/>
 <path fill="${hair}" d="${i%2?'M22 50Q15 18 48 16Q76 12 78 48Q57 41 49 26Q42 39 22 50':'M22 42Q16 14 49 14T77 45L68 34Q43 38 38 28L33 36L30 33Z'}"/>
 <g fill="none" stroke="#342a39" stroke-width="2.2" stroke-linecap="round"><path d="M33 43q4-2 8-1m17 0q5-1 8 1M38 49v3m23-3v3M44 62q6 5 12 0"/>
 ${glasses?'<path d="M27 46h19v6q-1 7-9 7t-10-7zM54 46h19v6q-1 7-9 7t-10-7zM46 48h8"/>':''}</g>
 <path stroke="white" stroke-width="3" fill="none" opacity=".72" d="M34 79q16 20 32 0"/></svg></span>`
}
const tabs={chat:'消息',staff:'员工',tasks:'任务',projects:'资源',note:'记忆',automation:'自动化',activity:'运行'}
const names={todo:'待处理',running:'进行中',blocked:'有阻塞',done:'已完成'}
let db,boardId=0,tab='chat',rid=Number(localStorage.getItem('room')),turns=[],more=false,side=innerWidth>1100,archive=false,opened=false,filter='',drafts={},fileDrafts={},busy=false,timer,seq=0,historySeq=0
const room=()=>db.rooms.find(x=>x.id===rid)
const harnessLabel=k=>({codex:'Codex',dsh:'DSH',mcode:'MiniMax Code'})[k]||k
const user=id=>esc(db.staff[id]?.name||id)
const label=r=>r.dm?user(r.lead)+(r.name?` · ${esc(r.name)}`:""):esc(r.name)
const portrait=(r,n)=>avatar(r.dm?r.lead:'group',n)
const time=t=>new Date(t*1000).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit'})
const stamp=t=>new Date(t*1000).toLocaleDateString('zh-CN',{month:'numeric',day:'numeric'})+' '+time(t)
function notify(msg){
 if(modal.open){$('#error').textContent=msg;return}
 $('#notice').textContent=msg;$('#notice').hidden=false
 clearTimeout(timer);timer=setTimeout(()=>$('#notice').hidden=true,3200)
}
async function api(path,body){
 const options=body instanceof FormData?{method:'POST',body}:body?{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}:{}
 const res=await fetch('/api/'+path,options)
 if(res.status===400&&body instanceof FormData)throw Error('请检查附件名称、消息内容和 @ 成员名')
 if(res.status===413&&body instanceof FormData)throw Error('每条消息最多 8 个附件，合计不超过 32 MiB')
 if(!res.ok&&path.startsWith('resources')&&res.status===400)throw Error(body?.kind==='skill'?'请检查技能目录，目录内需要有 SKILL.md 文件。':body?.kind==='secret'?'请检查资源名称、环境变量名和凭据值。':'请检查资源名称及目录路径。外部目录必须已存在且位于允许访问的根目录中。')
 if(!res.ok&&path==='resources'&&res.status===409)throw Error('名称重复，或所选目录与已注册目录重叠。')
 if(!res.ok&&path.startsWith('memory/')&&res.status===409)throw Object.assign(Error('记忆文件冲突'),{status:409})
 if(!res.ok)throw Error(({413:'请求过大，请减少提交的内容',400:'请检查填写内容、成员或 @ 名称',412:'请在群设置中指定可读写的主工作目录',403:'无权执行此操作',409:'名称重复、会话正忙或版本已改变，请刷新后重试'})[res.status]||'服务暂时不可用，请稍后重试')
 if(res.status===200)return res.json()
}
function navigation(){
 $('nav').innerHTML=`<svg class="logo" viewBox="0 0 36 36"><rect width="36" height="36" rx="11" fill="#7863ff"/><path d="M6 25 16 8h5L11 25zm9 0 7-12 8 12h-6l-2-4-2 4z" fill="white"/></svg>`+
 Object.entries(tabs).map(([k,v])=>btn('tab',v,k,k===tab?'selected':'',k)).join('')+'<span class="me">我</span>'
 document.title=tabs[tab]+' · ADX Team'
}
function contact(r){
 return `<button class="contact ${r.id===rid?'on':''}" data-act="open" data-id="${r.id}">${portrait(r)}<div class="grow">
 <div class="between"><b class="cut">${label(r)}</b><small>${r.stamp?time(r.stamp):''}</small></div>
 <p class="cut">${r.pending?'成员正在处理…':esc(r.preview||(r.dm?db.staff[r.lead].title:Object.keys(r.roles).length+' 位员工'))}</p></div></button>`
}
function roomList(){
 const search=$('#search').value.toLowerCase()
 const items=db.rooms.filter(r=>(r.dm?db.staff[r.lead].name:r.name).toLowerCase().includes(search))
 const groups=items.filter(r=>!r.dm&&!r.archived),old=items.filter(r=>r.archived)
 $('#rooms').innerHTML=`<div class="cap">项目群　${groups.length}</div>${groups.map(contact).join('')}
 ${btn('group','组建临时团队','plus','dash')}
 <div class="cap">私聊</div>${items.filter((r,i,a)=>r.dm&&a.findIndex(x=>x.dm&&x.lead===r.lead)===i).map(contact).join('')}
 ${old.length?btn('archiveList','已归档 · '+old.length,'archive','muted')+(archive?old.map(contact).join(''):''):''}`
}
function chat(){
 const r=room()
 main.classList.toggle('chatting',opened)
 main.innerHTML=`<aside><div class="between"><h1>消息</h1>${btn('group','新建任务群','plus','square primary')}</div>
 <div class="search">${icon('search')}<input id="search" placeholder="搜索员工或群聊" aria-label="搜索员工或群聊"></div><div id="rooms"></div>
 <div class="foot between"><strong>ADX Team</strong><span class="online">ADX 会话</span></div></aside>
 <div class="thread"><header class="between"></header><div id="feed"></div>
 <div class="compose">${r.archived?'<p class="hint">此群已归档 · 可在群设置中恢复</p>':`<form id="composer" class="composer">
 <textarea id="text" aria-label="消息内容" maxlength="6000" rows="2" placeholder="${r.dm?'给 '+label(r)+' 发消息…':'发给负责人 '+user(r.lead)+'，或 @ 其他成员…'}">${esc(drafts[rid])}</textarea>
 <div class="row attachments"><input id="upload" type="file" aria-label="选择附件" multiple hidden>${btn('attach','添加附件','plus')}
 <small>最多 8 个 · 合计 32 MiB · ${r.dm?'存入员工个人目录':'群成员可见'}</small></div>
 <div id="file-list" aria-live="polite"></div>
 <div class="between"><div class="row">${r.dm?'':btn('mention','@ 成员')}</div>
 <button class="primary" id="send" aria-label="发送" aria-keyshortcuts="Control+Enter">发送 ${icon('send')}</button></div></form>
 <div class="hint">Ctrl + Enter 发送　·　Enter 换行　·　@成员 指定回复人</div>`}</div></div><div class="info" hidden></div>`
 $('#search').value=filter
 roomList(); chromeRoom();showFiles();feed(true)
}
function chromeRoom(){
 const r=room()
 $('header').innerHTML=`<div class="row">${btn('back','返回','back','square mobile')}${portrait(r,40)}<div class="grow"><h2 class="cut">${label(r)}</h2><p class="cut">${r.dm?esc(db.staff[r.lead].title):r.archived?'已归档':Object.keys(r.roles).length+' 位员工 · '+user(r.lead)+' 负责'}</p></div></div>
 <div class="actions">${r.dm||r.archived?'':btn('tab','本群任务看板','tasks','square','tasks')}${btn("group","新建任务群","plus","square")}${btn(r.dm?'employee':'group',r.dm?'员工资料':'群设置','pen','square',r.dm?r.lead:r.id)}${btn('side','会话信息','panel','square')}</div>`
 const panel=$('.info')
 panel.hidden=!side
 if($('#send'))$('#send').innerHTML=(r.pending?'继续发送 ':'发送 ')+icon('send')
 if(!side)return
 panel.innerHTML=`<div class="between"><h3>${r.dm?'员工资料':'群成员'}</h3>${btn('side','关闭','close','square')}</div>
 ${Object.entries(r.roles).map(([id,title])=>`<div class="row">${avatar(id,36)}<div class="grow"><strong class="cut">${user(id)}</strong><p class="cut">${esc(title||db.staff[id].title)} · ${harnessLabel(db.staff[id].harness)}</p></div>${!r.dm&&r.lead===id?'<span class="badge">负责人</span>':''}</div>`).join('')}
 ${r.dm?btn('employee','编辑员工','pen','line',r.lead):btn('group','管理成员与角色','staff','line',r.id)}
 <section><h3>工作指南</h3>${btn(r.dm?'employee':'group',r.dm?'/personal/AGENTS.md':'/shared/AGENTS.md','pen','line',r.dm?r.lead:r.id)}</section>
 <section><h3>长期记忆</h3>${btn('openMemory',r.dm?'/personal/MEMORY.md':'/shared/MEMORY.md','pen','line',r.dm?'employees/'+r.lead:'groups/'+r.id)}</section>
 <section><h3>目录、凭据与技能</h3>${r.dm&&db.staff[r.lead].config_dir?`<p>原生配置 · ${esc(resourceName(db.staff[r.lead].config_dir))} · <code>/harness-config</code></p>`:''}<p>个人目录 · <code>/personal</code></p>${r.dm?'':'<p>群共享 · <code>/shared</code></p>'}<p>会话工作区 · <code>/work</code></p>
 <small>${r.dm?'个人目录随员工跨群使用。':'成员各有工作区，放入 /shared 的文件全群可见。'}</small>
 ${resourceSummary(r.dm?db.staff[r.lead].resources:r.resources)}${r.workspace?`<p>主工作目录 · ${esc(resourceName(r.workspace))}</p>`:''}</section>
 ${r.dm?'':`<section><h3>群任务清单</h3>${r.checklist?.map(t=>taskCard(t,r)).join('')||'<p>由负责人在 /shared/TASKS.md 维护</p>'}</section>`}`
}
function messageView(t){
 if(t.answer)return replyView(t)
 const status={read:user(t.target)+' 已通过收件箱读取',injected:'已追加到 '+user(t.target)+' 的当前任务',notice:'群公告 · 仅在时间线展示',sending:'正在追加给 '+user(t.target),queued:'已排队 · 等待 '+user(t.target),unknown:'上次执行中断，投递结果待确认'}
 const label=status[t.state]||''
 if(t.automatic)return `<div class="receipt">${user(t.sender)} 的答复已自动回传给 ${user(t.target)} · #${t.request}${label?' · '+label:''}</div>`
 const link=t.request?`回复 ${user(t.target)} · #${t.request}`:t.state==='notice'?'':'#'+t.id
 const sender=t.sender?`<div class="msg">${avatar(t.sender,36)}<div><strong>${user(t.sender)}</strong><small>${stamp(t.stamp)} ${link}</small><div class="bubble md">${renderMarkdown(t.message)}</div></div></div>`:`<div class="msg mine"><div><div class="bubble">${esc(t.message)}</div></div></div>`
 return sender+(label?`<div class="receipt">${label}</div>`:'')
}
function replyView(t){
 const r=room()
 const reports=t.reports||[]
 const failure={cancelled:'已停止本轮推理。',timed_out:'本轮已超时，请先核对已执行的操作。',model_transport:'模型连接中断，本轮未完成。网络恢复后可继续发送消息。已执行的操作可能生效，请先核对进度。',unknown:'执行结果未知，请先核对工作区和外部操作。',recovery_required:'原生会话暂时无法续接。请检查执行器和会话目录，或新建上下文后再发送。',context_reset:'已重置上下文，原请求没有重发。'}[t.state]||'回复未完成，请查看活动记录。'
 const reset=t.failed&&t.state==='recovery_required'&&t.session&&!r.archived?btn('resetContext','新建上下文','','line',t.session+'/'+t.id):''
 const timeline=reports.length?`<details class="turn-reports" data-turn="${t.id}" ${t.reply||t.failed?'':'open'}><summary>进展 · ${reports.length}</summary>${reports.map(x=>`<div class="md"><time>${time(x.stamp)}</time>${renderMarkdown(x.body)}</div>`).join('')}</details>`:''
 return `<div class="msg">${avatar(t.target,36)}<div><strong>${user(t.target)}</strong><small>${t.answer?stamp(t.stamp):"回复中"}</small>${timeline}
 <div id="reply-${t.id}" class="bubble md">${renderMarkdown(t.reply||(t.failed?failure:'正在回复…'))}</div>
 ${reset}<div id="progress-${t.id}"></div>
 ${t.reply&&!r.archived?btn('quote','引用','','',t.id):''}</div></div>`
}
function feed(scroll=false){
 const r=room(),box=$('#feed'),atEnd=box.scrollHeight-box.scrollTop-box.clientHeight<100
 if(!turns.length){
 box.innerHTML=`<div class="intro"><div class="hero"><svg viewBox="0 0 360 155" aria-hidden="true">
 <ellipse cx="180" cy="78" rx="139" ry="47" transform="rotate(-12 180 78)" stroke="#d5d3f9" stroke-dasharray="5 6" fill="none"/>
 <ellipse cx="180" cy="78" rx="101" ry="58" transform="rotate(14 180 78)" fill="#f6f5ff" stroke="#ebe8ff"/>
 <path fill="#9278fa" d="M84 22q1 16 15 16-14 1-15 16-1-15-15-16 14 0 15-16M277 86q1 11 12 12-11 1-12 12-1-11-12-12 11 0 12-12"/>
 <circle cx="89" cy="120" r="5" fill="#57d5b8"/><circle cx="267" cy="27" r="6" fill="#ffbd73"/></svg>${portrait(r,106)}</div>
 <h1>${r.dm?'和 '+label(r)+' 开始协作':label(r)}</h1>
 <p>${r.dm?esc(db.staff[r.lead].title)+' · 聊聊想法，或直接交给我一项任务。':'由 '+user(r.lead)+' 默认回复，也可以 @ 指定员工。'}</p>
 ${r.archived?'':`<div class="chips">${btn('suggest','梳理一个想法','spark','','0')}${btn('suggest','拆解工作计划','list','','1')}</div>`}</div>`
 return
 }
 const expanded=new Map([...box.querySelectorAll('.turn-reports')].map(e=>[e.dataset.turn,e.open]))
 const finished=new Set(turns.filter(t=>t.answer).map(t=>t.id))
 const live=turns.filter(t=>t.state==='running'&&!finished.has(t.id))
 box.innerHTML=(more?btn('older','查看更早的消息'):'')+turns.map(messageView).join('')+live.map(replyView).join('')
  for(const el of box.querySelectorAll(".turn-reports"))if(expanded.has(el.dataset.turn))el.open=expanded.get(el.dataset.turn)
 paintLive()
 if(scroll||atEnd)box.scrollTop=box.scrollHeight
}

let selectedMemory=''
async function memoryPage(path=selectedMemory){
 const files=[
  ...Object.entries(db.staff).map(([id,e])=>({path:'employees/'+id,label:'个人 · '+e.name,file:'/personal/MEMORY.md'})),
  ...db.rooms.filter(r=>!r.dm).map(r=>({path:'groups/'+r.id,label:'群 · '+r.name+(r.archived?'（已归档）':''),file:'/shared/MEMORY.md'}))
 ]
 if(!files.length){main.innerHTML='<section class="sheet"><div><h1>长期记忆</h1><p>创建员工或项目群后即可管理记忆文件。</p></div></section>';return}
 const current=files.find(x=>x.path===path)||files.find(x=>x.path===(room()?.dm?'employees/'+room().lead:'groups/'+rid))||files[0]
 selectedMemory=current.path
 main.innerHTML=`<section class="sheet"><div><h1>长期记忆</h1>
 <p>员工按需读写文件。个人记忆由该员工跨群使用，群记忆对全体群成员可见。</p>
 <div class="panel"><label>记忆归属<select id="memory-owner">${files.map(x=>`<option value="${x.path}" ${current===x?'selected':''}>${esc(x.label)}</option>`).join('')}</select></label>
 <div class="between"><code>${current.file}</code><button type="button" class="line" id="reload-memory">重新读取</button></div>
 <div id="memory-file">读取中…</div></div></div></section>`
 const box=$('#memory-file'),owner=$('#memory-owner')
 let previous='',editor
 function load(next){
  if(editor&&editor.value!==previous.replace(/\r\n?/g,'\n')&&!confirm('放弃未保存的修改？')){owner.value=current.path;return}
  memoryPage(next)
 }
 owner.onchange=()=>load(owner.value)
 $('#reload-memory').onclick=()=>load(current.path)
 const endpoint='memory/'+current.path
 try{previous=await api(endpoint)}catch(e){box.textContent='无法读取记忆，请检查文件格式和大小。';return}
 if(!box.isConnected)return
 box.innerHTML=`<form id="memory"><label>Markdown 内容<textarea rows="14" placeholder="还没有记忆，可由你或员工填写。"></textarea></label>
 <small>最多 64 KiB，保存后直接写入文件。请勿填写凭据。</small>
 <footer><button class="primary">保存记忆</button></footer><p role="status"></p></form>`
 editor=box.querySelector('textarea')
 editor.value=previous
 const form=box.querySelector('form'),status=box.querySelector('[role=status]')
 form.onsubmit=async e=>{
  e.preventDefault();e.stopPropagation()
  const text=editor.value
  if(new TextEncoder().encode(text).length>65536){status.textContent='内容超过 64 KiB';return}
  const controls=[editor,owner,$('#reload-memory'),form.querySelector('button')]
  controls.forEach(x=>x.disabled=true)
  try{await api(endpoint,{text,previous});previous=text;status.textContent='已保存'}
  catch(e){status.textContent=e.status===409?'文件已被修改。请复制你的修改，再重新读取并合并。':e.message}
  finally{controls.forEach(x=>x.disabled=false)}
 }
}

function taskCard(t,r){
 return `<button class="task" data-act="open" data-id="${r.id}"><div class="between"><small>${label(r)}</small><span class="badge">${names[t.stage]}</span></div><strong>${esc(t.title)}</strong></button>`
}
function page(){
 navigation()
 if(!db.rooms.length&&['chat','tasks','automation'].includes(tab)){
   main.classList.remove('chatting')
   main.innerHTML=`<section class="sheet"><div><h1>创建第一位员工</h1><p>选择执行器和原生配置目录，创建后就可以私聊或组建项目群。</p>${btn('employee','创建员工','plus','primary')}</div></section>`
   return
 }
 if(tab==='chat')return chat()
 main.classList.remove('chatting')
 if(tab==='projects')return projectsPage()
 if(tab==='automation')return automationPage()
 if(tab==='activity')return activityPage()
 let body=''
 if(tab==='staff'){
 body=`<div class="between"><h1>员工通讯录</h1>${btn('employee','创建员工','plus','primary')}</div><p>职位跟随员工，具体角色在每个项目群中单独指定。</p>
 <div class="cards">${db.rooms.filter((r,i,a)=>r.dm&&a.findIndex(x=>x.dm&&x.lead===r.lead)===i).map(r=>`<div class="panel"><div class="row">${portrait(r,54)}<div class="grow"><h2>${label(r)}${db.staff[r.lead].disabled?" · 已停用":""}</h2><p>${esc(db.staff[r.lead].title)} · ${harnessLabel(db.staff[r.lead].harness)} · ${esc(db.staff[r.lead].model||"默认模型")}${db.reasoning_efforts[db.staff[r.lead].harness]?.length?' · 推理 '+esc(db.staff[r.lead].reasoning_effort||'跟随会话'):''}</p></div></div>
 <p>参与 ${db.rooms.filter(g=>!g.dm&&!g.archived&&Object.hasOwn(g.roles,r.lead)).length} 个项目群 · ${db.staff[r.lead].resources.length} 项附加资源</p><footer>${btn('employee','编辑','pen','line',r.lead)}${btn('open','发消息','chat','primary',r.id)}</footer></div>`).join('')}</div>`
 }else if(tab==='tasks'){
 const active=db.rooms.filter(r=>!r.dm&&!r.archived)
 const current=active.find(r=>r.id===boardId)
 const groups=current?[current]:active
 const choice=(id,name)=>`<button data-act="boardGroup" data-id="${id}" aria-pressed="${id===(current?.id??0)}">${name}</button>`
 const items=groups.flatMap(r=>(r.checklist||[]).map(t=>({t,r})))
 const unavailable=groups.filter(r=>r.checklist===null)
 body=`<h1>群任务看板</h1>
 <div class="board-groups" role="group" aria-label="按群筛选">${choice(0,'全部项目')}${active.map(r=>choice(r.id,label(r))).join('')}</div>
 <p>共 ${items.length} 项 · 负责人在各群的 <code>/shared/TASKS.md</code> 维护进度。点击卡片回到群聊。</p>
 ${unavailable.length?`<p>无法读取清单 · ${unavailable.map(label).join('、')}</p>`:''}
 <div class="lanes">${Object.keys(names).map(stage=>{
 const tasks=items.filter(({t})=>t.stage===stage)
 return `<div class="lane"><h3>${names[stage]}　${tasks.length}</h3>${tasks.map(({t,r})=>taskCard(t,r)).join('')||'<p>暂无任务</p>'}</div>`
 }).join('')}</div>`
 }else if(tab==='note')return memoryPage()
 main.innerHTML=`<section class="sheet"><div>${body}</div></section>`
}
function show(title,body,form='',submit='保存'){
 modal.innerHTML=`<div class="between"><h2>${title}</h2>${btn('close','关闭','close','square')}</div>${form?`<form id="${form}">${body}<footer>${btn('close','取消')}<button class="primary">${submit}</button></footer></form>`:body}<div id="error" role="alert"></div>`
 if(!modal.open)modal.showModal()
}
const textField=(title,k,value,max)=>`<label>${title}<input required name="${k}" value="${esc(value)}" maxlength="${max}"></label>`
const area=(title,k,value,max=2000)=>`<label>${title}<textarea name="${k}" rows="3" maxlength="${max}">${esc(value)}</textarea></label>`
function effortPicker(harness,value){
 const levels=db.reasoning_efforts[harness]||[]
 if(!levels.length)return '<small>当前执行器未提供推理强度选项。</small>'
 return `<label>推理强度<select name="reasoning_effort"><option value="">跟随原生会话</option>${levels.map(level=>`<option value="${esc(level)}" ${value===level?'selected':''}>${esc(level)}</option>`).join('')}</select></label>
 <small>下次独立推理时应用。可用档位取决于模型，跟随原生会话时不覆盖已有设置。</small>`
}
function guideEditor(kind,body){
 const personal=kind==='employees'
 return `<section class="guide"><div class="between"><strong>${personal?'个人工作指南':'项目协作指南'}</strong>${btn('resetGuide','恢复默认','','line',kind)}</div>
 <label><small>${personal?'/personal':'/shared'}/AGENTS.md · ${personal?'跨群使用，记录职责与工作习惯':'成员共享，记录项目背景与协作约定'}</small>
 <textarea name="guide" rows="6" maxlength="16000" spellcheck="false">${esc(body)}</textarea></label>
 <small>保存到目录，员工可自行读取和修改。内容不会自动加入每条消息。</small></section>`
}
async function employee(id){
 const body=id?await api('guides/employees/'+id):db.guides.employees
 const e=db.staff[id]||{}
 show(id?'编辑员工':'创建员工',`<input type="hidden" name="id" value="${id}">${textField('姓名（唯一，不含空格或 @）','name',e.name,24)}${textField('职位','title',e.title,100)}<label>执行器<select name="harness">${db.harnesses.map(k=>`<option value="${k}" ${k===e.harness?'selected':''}>${harnessLabel(k)}</option>`).join('')}</select></label><label>模型 ID（可选）<input name="model" maxlength="192" value="${esc(e.model)}" placeholder="留空使用原生配置默认值"></label><small>模型设置从下一条消息生效。更换执行器后，已有对话需确认新建原生上下文。</small><div id="effortPicker"></div><label>原生配置目录<select name="config_dir" required><option value="">选择已登记的目录</option>${resources().filter(isDirectory).map(r=>`<option value="${r.id}" ${r.id===(e.config_dir||db.defaults[e.harness||db.harnesses[0]])?'selected':''}>${esc(r.name)}</option>`).join('')}</select></label><small>目录会挂载到 /harness-config，执行器直接读取模型与凭据。DSH 和 MiniMax Code 只读，Codex 可写以刷新登录。请只授权专用目录。</small>
 ${guideEditor('employees',body)}
 ${resourcePicker('employee',e)}
 ${id?db.rooms.filter(g=>!g.dm&&!g.archived&&Object.hasOwn(g.roles,id)&&g.resources?.length).map(g=>`<details class="resourcePicker"><summary>仅在群内可用 · ${esc(g.name)}</summary>${resourceSummary(g.resources)}</details>`).join(''):''}
 <label><input name="disabled" type="checkbox" ${e.disabled?'checked':''}> 停用员工</label>`,'employee')
 const picker=document.querySelector('select[name=harness]')
 const updateEffort=value=>{$('#effortPicker').innerHTML=effortPicker(picker.value,value)}
 updateEffort(e.reasoning_effort)
 picker.onchange=()=>{updateEffort('');picker.form.elements.model.value="";picker.form.elements.config_dir.value=db.defaults[picker.value]||''}
}
async function group(id){
 const body=id?await api('guides/groups/'+id):db.guides.groups
 const g=db.rooms.find(x=>x.id===Number(id))||{roles:{}}
 show(id?'群设置':'新建任务群',`<input type="hidden" name="id" value="${id}">${textField('群名称','name',g.name,80)}
 <label>成员与项目角色</label><small>勾选员工加入此群，角色留空时沿用职位。新成员可以读取近期群消息。</small>
 ${Object.entries(db.staff).map(([key,e])=>`<div class="slot"><input type="checkbox" name="member" id="m${key}" value="${key}" ${Object.hasOwn(g.roles,key)?'checked':''}>${avatar(key,32)}<label for="m${key}">${user(key)}</label><input class="field" aria-label="项目角色" placeholder="${esc(e.title)}" maxlength="80" name="role${key}" value="${esc(g.roles[key])}"></div>`).join('')}
 <label>群负责人<select required name="lead"></select></label>${guideEditor('groups',body)}
 ${resourcePicker('group',g)}
 ${id?`<label><input type="checkbox" name="archived"  ${g.archived?'checked':''}> 归档此群，保留历史记录</label>`:''}`,'group',id?'保存设置':'创建任务群')
 leaders(g.lead)
 refreshPrimary($('#group'))
}
function options(ids,selectedId){
 return ids.map(k=>`<option value="${k}" ${selectedId===k?'selected':''}>${user(k)}</option>`).join('')
}
function leaders(lead){
 const el=$('[name=lead]')
 el.innerHTML=options(new FormData($('#group')).getAll('member'),lead||el.value)
}
async function loadTurns(older=false){
 const n=++historySeq
 const items=await api('rooms/'+rid+'/messages'+(older?'?before='+turns[0].seq:''))
 if(n!==historySeq||tab!=='chat')return
 if(older){more=items.length===50;turns=items.concat(turns)}
 else if(turns.length>50&&items.length){turns=turns.filter(x=>x.seq<items[0].seq).concat(items)}
 else{turns=items;more=items.length===50}
}
async function openRoom(id){
 if(innerWidth<=1000)side=false;rid=id;localStorage.setItem('room',rid);opened=true;tab='chat';filter='';turns=[];more=false
 archive=room().archived
 page();await loadTurns();if(tab==='chat'&&rid===id)feed(true)
}
async function refresh(force=false){
 const n=++seq,next=await api('board')
 if(n!==seq)return
 const old=db,prev=old&&room()
 db=next
 if(!force&&JSON.stringify(old)===JSON.stringify(next))return
 if(!db.rooms.length){rid=0;turns=[];page();return}
 if(!old||!room()||!prev){
   if(!room())rid=(db.rooms.find(r=>!r.archived)||db.rooms[0]).id
   archive=room().archived
   page()
   if(tab==='chat'){await loadTurns();if(tab==='chat')feed(true)}
   return
 }
 if(tab==='chat'){
 roomList()
 const r=room()
 if(prev?.archived!==r.archived||prev?.lead!==r.lead||prev?.name!==r.name)chat()
 chromeRoom()
 if(prev?.last!==r.last||prev?.pending!==r.pending||r.pending||force){
 await loadTurns()
 if(tab==='chat')feed()
 }
 }else if(tab==='projects')drawCatalog()
 else if(['tasks','staff'].includes(tab))page()
}
async function post(path,payload,after){
 if(busy)return
 busy=true
 try{
 const value=await api(path,payload)
 if(modal.open)modal.close()
 await refresh(true)
 if(after)await after(value)
 }finally{busy=false}
}
function showFiles(){
 const list=$('#file-list')
 if(!list)return
 list.innerHTML=(fileDrafts[rid]||[]).map((f,i)=>`<span class="file-item"><span title="${esc(f.name)}">${esc(f.name)}</span>${btn('removeFile','移除 '+esc(f.name),'close','square',i)}</span>`).join('')
}
function compose(id,message,files){
 if(!files.length)return {path:'rooms/'+id+'/messages',payload:{message}}
 validateFiles(files)
 const payload=new FormData()
 payload.append('message',message)
 for(const file of files)payload.append('file',file)
 return {path:'rooms/'+id+'/attachments',payload}
}
function validateFiles(files){
 if(files.length>8)throw Error('每条消息最多 8 个附件')
 if(files.reduce((n,f)=>n+f.size,0)>32*1024*1024)throw Error('附件合计不能超过 32 MiB')
}
document.addEventListener('input',e=>{
 if(e.target.id==='search'){filter=e.target.value;roomList()}
 if(e.target.id==='text')drafts[rid]=e.target.value
})
document.addEventListener('change',e=>{
 if(e.target.name==='member')leaders()
 if(e.target.id==='upload'){
   const files=[...(fileDrafts[rid]||[]),...e.target.files]
   e.target.value=''
   try{validateFiles(files)}catch(error){return notify(error.message)}
   fileDrafts[rid]=files
   showFiles()
 }
})
document.addEventListener('keydown',e=>{
 if(e.target.id==='text'&&e.key==='Enter'&&e.ctrlKey&&!e.metaKey&&!e.altKey&&!e.shiftKey&&!e.isComposing&&e.keyCode!==229){
 e.preventDefault();if(!e.repeat&&!busy)$('#composer').requestSubmit()
 }
})
async function submit(f){
 const fd=new FormData(f),v=Object.fromEntries(fd)
 if(f.elements.guide)v.previous=f.elements.guide.defaultValue
 switch(f.getAttribute('id')){
 case 'composer':{
 const message=$('#text').value.trim(),id=rid,files=fileDrafts[id]||[]
 if((!message&&!files.length)||busy)return
 drafts[id]=$('#text').value
 if(message.startsWith('@')&&!Object.keys(room().roles).some(k=>db.staff[k].name.toLowerCase()===message.slice(1).split(/\s/)[0].toLowerCase()))return notify('请在开头使用 @成员名，再输入空格和消息')
 const {path,payload}=compose(id,message,files)
 const send=$('#send')
 if(files.length){send.disabled=true;send.textContent='上传中…'}
 try{
   return await post(path,payload,()=>{
     delete fileDrafts[id]
     if(id===rid&&$('#text')?.value.trim()===message){drafts[id]='';$('#text').value=''}
     if($('#feed')&&rid===id){showFiles();feed(true)}
   })
 }finally{
   if(files.length&&send.isConnected){send.disabled=false;chromeRoom()}
 }
 }
 case 'createResource':{
 const resource={name:v.name.trim(),kind:v.kind}
 if(v.kind==='directory'||v.kind==='skill')resource.source=[v.root,v.path.trim()].filter(Boolean).join('/')
 if(v.kind==='secret'){
   resource.source=v.source
   resource.value=v.value
 }
 return post('resources',resource,()=>notify('已添加资源，可在员工或群中分配权限'))
 }
 case 'employee':{
 const {id,...e}=v
 e.model=e.model.trim()
 e.resources=collectBindings(f);e.disabled=!!v.disabled;e.config_dir=Number(e.config_dir)||null
 return post('staff'+(id?'/'+id:''),e,dm=>dm?openRoom(dm):notify('已更新员工资料'))
 }
 case 'group':{
 const roles=Object.fromEntries(fd.getAll('member').map(id=>[id,v['role'+id]]))
 if(!v.lead)return notify('请至少选择一位员工')
 return post('rooms',{id:Number(v.id)||null,name:v.name,lead:v.lead,roles,resources:collectBindings(f),workspace:Number(v.workspace)||null,guide:v.guide,previous:v.previous,archived:!!v.archived},openRoom)
 }
 }
}
function insert(text){
 $('#text').value=text;drafts[rid]=text;$('#text').focus()
}
async function click({act,id}){
 const n=Number(id)
 switch(act){
 case 'attach':$('#upload').click();break
 case 'removeFile':fileDrafts[rid].splice(n,1);showFiles();break
 case 'openMemory':selectedMemory=id;return click({act:'tab',id:'note'})
 case 'boardGroup':boardId=n;page();break
 case 'tab':
  if(id==='tasks')boardId=rid
  tab=id;opened=false;if(innerWidth<=1000)side=false;page();if(tab==='chat'&&room()){await loadTurns();if(tab==='chat')feed()}break
 case 'pause':case 'resume':case 'stop':case 'resetContext':{
  const [session,turn]=id.split('/').map(Number)
  if(!session||!turn)return
  if(act==='resetContext'&&!confirm('确认新建原生上下文？聊天记录和工作区会保留。员工不再自动续接旧对话，之前的请求不会自动重发。'))return
  const action=({stop:'interrupt',resetContext:'reset'})[act]||act
  return post('sessions/'+session+'/'+action,{turn},()=>{if(act==='stop')notify('已请求停止本轮推理');if(act==='resetContext')notify('已重置上下文，请发送新的消息')})
 }
 case 'back':opened=false;main.classList.remove('chatting');side=false;$('.info').hidden=true;break
 case 'open':modal.close();return openRoom(n)
 case 'close':modal.close();break
 case 'createResource':createResource();break
 case 'unregister':return unregister(n)
 case 'employee':return employee(id)
 case 'group':if(!db.rooms.length)return notify('请先创建员工');return group(id)
 case 'resetGuide':modal.querySelector('[name=guide]').value=db.guides[id];break
 case 'archiveList':archive=!archive;roomList();break
 case 'side':side=!side;chromeRoom();break
 case 'mention':show('选择回复成员',Object.keys(room().roles).map(key=>btn('at','@'+user(key),'','line',key)).join(' '));break
 case 'at':modal.close();insert('@'+db.staff[id].name+' '+$('#text').value.replace(/^@\S+\s*/,''));break
 case 'suggest':insert(['帮我梳理这个想法，先提出三个关键问题：','请把下面的目标拆成一份可执行的工作计划：'][n]);break
 case 'older':{
 const feedBox=$('#feed'),h=feedBox.scrollHeight
 await loadTurns(true);if(tab==='chat'){feed();feedBox.scrollTop=feedBox.scrollHeight-h}
 }
 }
}
document.addEventListener('click',e=>{const button=e.target.closest('[data-act]');if(button&&!busy)click(button.dataset).catch(e=>notify(e.message))})
document.addEventListener('submit',e=>{e.preventDefault();if(!busy)submit(e.target).catch(e=>notify(e.message))})
matchMedia('(max-width:1000px)').addEventListener('change',event=>{side=!event.matches;if(db&&tab==='chat')chromeRoom()})
async function poll(){
 try{if(!busy)await refresh()}catch{notify('连接失败，正在重试')}
 setTimeout(poll,db?.rooms.some(r=>r.pending)?1200:4000)
}
poll()

let activities=[]
const isActive=r=>['pending','cancelling','paused','pausing','resuming'].includes(r.status)
const stopButton=r=>{
 const turn=/^turn\/(\d+)$/.exec(r.request)?.[1]
 if(!turn||!['pending','paused'].includes(r.status))return ''
 const target=r.session+'/'+turn
 return (r.status==='paused'?btn('resume','继续','','line',target):btn('pause','暂停','','line',target))+btn('stop','停止推理','','line',target)
}
function paintLive(){
 const box=$('#feed')
 if(tab!=='chat'||!box)return
 const end=box.scrollHeight-box.scrollTop-box.clientHeight<70
 for(const t of turns){
  if(t.state!=='running'&&!(t.answer&&t.failed))continue
  const r=activities.find(x=>x.request==='turn/'+t.id)
  if(!r||!$('#reply-'+t.id))continue
  if(t.failed&&r.status!=='cancelled')continue
  const reply=$('#reply-'+t.id)
  const text=r.status==='cancelled'?'已停止本轮推理':r.text||((r.tools||[]).some(x=>x.name==='execute')?'已调用执行工具，等待回复…':'正在回复…')
  if(reply.liveText!==text){
   reply.innerHTML=renderMarkdown(text)
   reply.liveText=text
  }
  $('#progress-'+t.id).innerHTML=stopButton(r)
 }
 if(end)box.scrollTop=box.scrollHeight
}
function activityPage(){
 const labels={failed:'执行失败',pausing:'请求暂停',paused:'已暂停',resuming:'恢复中',timed_out:'超时',pending:'推理中',done:'完成',unknown:'结果未知',cancelled:'已停止',cancelling:'正在停止'}
 const rows=activities.map((r,i)=>`<article class="panel run"><div class="between"><strong>${user(r.agent.slice(5))} · ${esc(r.model)} </strong><span>${r.reason==="recovery_required"?"需恢复上下文":r.reason==="model_transport"?"模型连接中断":esc(labels[r.status]||r.status)} ${stopButton(r)}</span></div>
 <p>${stamp(r.started)} · 会话 ${r.session}</p>
 <small><span data-elapsed="${i}">${elapsed(r)}</span> 秒　输入 ${r.input} / 输出 ${r.output} tokens</small>
 <div class="trace">${r.tools.map(x=>`<div><b>${esc(x.name)}</b>　${esc(x.detail)}</div>`).join('')}</div><div class="md">${renderMarkdown(r.text)}</div></article>`).join('')
 main.innerHTML=`<section class="sheet"><div><h1>运行记录</h1><p>${activities.filter(isActive).length} 个推理正在进行</p>${rows||'暂无运行记录'}</div></section>`
}
function elapsed(row){
 const extra=isActive(row)?performance.now()-row.received:0
 return ((row.elapsed_ms+extra)/1000).toFixed(1)
}
setInterval(()=>{
 if(tab!=='activity')return
 for(const node of main.querySelectorAll('[data-elapsed]')){
  const row=activities[node.dataset.elapsed]
  if(row&&isActive(row))node.textContent=elapsed(row)
 }
},1000)
const activityKey=r=>JSON.stringify([r.session,r.request])
function applyActivity(rows,order){
 const now=performance.now()
 const byKey=new Map(activities.map(r=>[activityKey(r),r]))
 const finished=rows.find(r=>{
  const prev=byKey.get(activityKey(r))
  return !isActive(r)&&prev&&isActive(prev)
 })
 for(const row of rows)byKey.set(activityKey(row),{...row,received:now})
 activities=order.map(k=>byKey.get(k))
 if(tab==='activity')activityPage()
 else paintLive()
 if(finished&&!modal.open&&tab!=='chat')notify((db?.staff[finished.agent.slice(5)]?.name||'员工')+(finished.status==='done'?' 已完成回复':' 已结束运行'))
}

const activityStream=new EventSource('/api/activity')
activityStream.onmessage=e=>{
 const rows=JSON.parse(e.data)
 applyActivity(rows,rows.map(activityKey))
}
activityStream.addEventListener('patch',e=>{
 const {rows,order}=JSON.parse(e.data)
 applyActivity(rows,order?order.map(pair=>JSON.stringify(pair)):activities.map(activityKey))
})
