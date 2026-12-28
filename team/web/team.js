const $=s=>document.querySelector(s)
const main=$('main'),modal=$('dialog')
const esc=x=>String(x??'').replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;').replaceAll("'","&#39;")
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
const names={todo:'待开始',running:'执行中',review:'复核中',approval:'待验收',done:'已完成',failed:'执行异常',rework:'待返工'}
let db,tab='chat',rid=Number(localStorage.getItem('room')),turns=[],more=false,side=innerWidth>1100,archive=false,opened=false,filter='',drafts={},selected=0,busy=false,timer,seq=0,historySeq=0,prior=''
const room=()=>db.rooms.find(x=>x.id===rid)
const harnessLabel=k=>({pi:'Pi',codex:'Codex',dsh:'DSH',mcode:'MiniMax Code'})[k]||'Pi'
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
 const res=await fetch('/api/'+path,body?{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}:{})
 if(!res.ok&&path.startsWith('resources')&&res.status===400)throw Error(body?.kind==='skill'?'请检查技能目录，目录内需要有 SKILL.md 文件。':body?.kind==='secret'?'请检查资源名称、环境变量名和凭据值。':'请检查资源名称及目录路径。外部目录必须已存在且位于允许访问的根目录中。')
 if(!res.ok&&path==='resources'&&res.status===409)throw Error('名称重复，或所选目录与已注册目录重叠。')
 if(!res.ok)throw Error(({413:'请求过大，请减少提交的内容',400:'请检查填写内容、成员或 @ 名称',412:'请在群或任务设置中指定可读写的主工作目录',403:'无权执行此操作',409:'名称重复、会话正忙或版本已改变，请刷新后重试'})[res.status]||'服务暂时不可用，请稍后重试')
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
 <p class="cut">${r.pending?user(r.target)+' 正在回复…':esc(r.preview||(r.dm?db.staff[r.lead].title:Object.keys(r.roles).length+' 位员工'))}</p></div></button>`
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
 <div class="row attachments"><label class="inline">附件<input id="upload" type="file" accept=".md,.txt,.csv,.json,.log,.diff,.patch"></label>
 ${r.dm?'':'<label class="inline"><input name="collaborate" type="checkbox">负责人分工</label>'}</div>
 <div class="between"><div class="row">${r.dm?'':btn('mention','@ 成员') }${btn('newTask','派子任务','tasks','',rid)}${r.dm?'':btn('coding','改代码','','',rid)}</div>
 <button class="primary" id="send" aria-label="发送">发送 ${icon('send')}</button></div></form>
 <div class="hint">Enter 发送　·　Shift + Enter 换行　·　@成员 指定回复人</div>`}</div></div><div class="info" hidden></div>`
 $('#search').value=filter
 roomList(); chromeRoom();feed(true)
}
function chromeRoom(){
 const r=room()
 $('header').innerHTML=`<div class="row">${btn('back','返回','back','square mobile')}${portrait(r,40)}<div class="grow"><h2 class="cut">${label(r)}</h2><p class="cut">${r.dm?esc(db.staff[r.lead].title):r.archived?'已归档':Object.keys(r.roles).length+' 位员工 · '+user(r.lead)+' 负责'}</p></div></div>
 <div class="actions">${btn("group","新建任务群","plus","square")}${btn(r.dm?'employee':'group',r.dm?'员工资料':'群设置','pen','square',r.dm?r.lead:r.id)}${btn('side','会话信息','panel','square')}</div>`
 const panel=$('.info')
 panel.hidden=!side
 if($('#send')){$('#send').disabled=!!r.pending;$('#send').innerHTML=r.pending?'回复中…':'发送 '+icon('send')}
 if(!side)return
 const tasks=db.tasks.filter(t=>t.input.room===rid)
 panel.innerHTML=`<div class="between"><h3>${r.dm?'员工资料':'群成员'}</h3>${btn('side','关闭','close','square')}</div>
 ${Object.entries(r.roles).map(([id,title])=>`<div class="row">${avatar(id,36)}<div class="grow"><strong class="cut">${user(id)}</strong><p class="cut">${esc(title||db.staff[id].title)} · ${harnessLabel(db.staff[id].harness)}</p></div>${!r.dm&&r.lead===id?'<span class="badge">负责人</span>':''}</div>`).join('')}
 ${r.dm?btn('employee','编辑员工','pen','line',r.lead):btn('group','管理成员与角色','staff','line',r.id)}
 <section><h3>工作指南</h3>${btn(r.dm?'employee':'group',r.dm?'/personal/AGENTS.md':'/shared/AGENTS.md','pen','line',r.dm?r.lead:r.id)}</section>
 ${r.dm?'<section><h3>私聊笔记</h3><p class="pre">'+(esc(db.staff[r.lead].note)||'尚未添加笔记')+'</p></section>':''}
 <section><h3>目录、凭据与技能</h3>${r.dm&&db.staff[r.lead].config_dir?`<p>原生配置 · ${esc(resourceName(db.staff[r.lead].config_dir))} · <code>/harness-config</code></p>`:''}<p>个人目录 · <code>/personal</code></p>${r.dm?'':'<p>群共享 · <code>/shared</code></p>'}<p>会话工作区 · <code>/work</code></p>
 <small>${r.dm?'个人目录随员工跨群使用。':'成员各有工作区，放入 /shared 的文件全群可见。'}</small>
 ${resourceSummary(r.dm?db.staff[r.lead].resources:r.resources)}${r.workspace?`<p>主工作目录 · ${esc(resourceName(r.workspace))}</p>`:''}</section>
 <section><h3>会话任务　${tasks.length}</h3>${tasks.map(taskCard).join('')||'<p>还没有关联任务</p>'}${r.archived?'':btn('newTask','新建子任务','plus','line',rid)}</section>`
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
 ${r.archived?'':`<div class="chips">${btn('suggest','梳理一个想法','spark','','0')}${btn('suggest','拆解工作计划','list','','1')}${btn('newTask','分配子任务','tasks','',rid)}</div>`}</div>`
 return
 }
 box.innerHTML=(more?btn('older','查看更早的消息'):'')+turns.map(t=>`<div class="msg mine"><div><div class="bubble">${esc(t.message)}</div></div></div>
 <div class="msg">${avatar(t.target,36)}<div><strong>${user(t.target)}</strong><small>${stamp(t.stamp)}${t.session?' · Session '+t.session:''}</small>
 <div id="reply-${t.id}" class="bubble">${esc(t.reply||(t.failed?'回复未完成，请检查模型服务。':'正在回复…'))}</div>
 <div id="progress-${t.id}"></div>${db.delegates.filter(([turn])=>turn===t.id).map(([,id])=>db.tasks.find(t=>t.id===id)).filter(Boolean).map(x=>x.coding?taskCard(x):meetingCard(x)).join('')}
 ${t.reply&&!r.archived?btn('convert','转为子任务','tasks','',t.id)+btn('quote','引用','','',t.id):''}</div></div>`).join('')
 paintLive()
 if(scroll||atEnd)box.scrollTop=box.scrollHeight
}

function taskCard(t){
 return `<button class="task" data-act="task" data-id="${t.id}"><div class="between"><small>T-${t.id}</small><span class="badge">${names[t.stage]}</span></div><strong>${esc(t.input.title)}</strong><small>${user(t.input.owner)}${t.input.reviewer?' → '+user(t.input.reviewer):''}</small></button>`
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
 <div class="cards">${db.rooms.filter((r,i,a)=>r.dm&&a.findIndex(x=>x.dm&&x.lead===r.lead)===i).map(r=>`<div class="panel"><div class="row">${portrait(r,54)}<div class="grow"><h2>${label(r)}${db.staff[r.lead].disabled?" · 已停用":""}</h2><p>${esc(db.staff[r.lead].title)} · ${harnessLabel(db.staff[r.lead].harness)} · ${esc(db.staff[r.lead].model||"默认模型")}</p></div></div>
 <p>参与 ${db.rooms.filter(g=>!g.dm&&!g.archived&&Object.hasOwn(g.roles,r.lead)).length} 个项目群 · ${db.staff[r.lead].resources.length} 项附加资源</p><footer>${btn('employee','编辑','pen','line',r.lead)}${btn('open','发消息','chat','primary',r.id)}</footer></div>`).join('')}</div>`
 }else if(tab==='tasks'){
 body=`<div class="between"><h1>任务看板</h1>${btn('group','新建任务群','plus','primary')}</div><p>共 ${db.tasks.length} 项任务 · ${db.tasks.filter(t=>t.stage==='approval').length} 项待验收</p><p>新任务建新群，在群内分配子任务或发起代码复核。</p><div class="lanes">${['todo','running','approval','done'].map(stage=>{
 const tasks=db.tasks.filter(t=>({review:'running',failed:'todo',rework:'todo'}[t.stage]||t.stage)===stage)
 return `<div class="lane"><h3>${names[stage]}　${tasks.length}</h3>${tasks.map(taskCard).join('')||'<p>暂无任务</p>'}</div>`
 }).join('')}</div>`
 }else{
 prior=db.memory
 body=`<h1>团队记忆</h1><p>团队约定可供所有员工使用。私聊笔记和群记忆分别在对应会话中管理。</p><form class="panel" id="memory"><h2>团队共享笔记</h2><label>仅在任务勾选使用团队记忆时传入模型<textarea name="note" maxlength="2000" rows="10">${esc(prior)}</textarea></label><p>选中的内容会进入会话历史，请勿填写密钥。</p><footer><button class="primary">保存记忆</button></footer></form>`
 }
 main.innerHTML=`<section class="sheet"><div>${body}</div></section>`
}
function show(title,body,form='',submit='保存'){
 selected=0
 modal.innerHTML=`<div class="between"><h2>${title}</h2>${btn('close','关闭','close','square')}</div>${form?`<form id="${form}">${body}<footer>${btn('close','取消')}<button class="primary">${submit}</button></footer></form>`:body}<div id="error" role="alert"></div>`
 if(!modal.open)modal.showModal()
}
const textField=(title,k,value,max)=>`<label>${title}<input required name="${k}" value="${esc(value)}" maxlength="${max}"></label>`
const area=(title,k,value,max=2000)=>`<label>${title}<textarea name="${k}" rows="3" maxlength="${max}">${esc(value)}</textarea></label>`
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
 show(id?'编辑员工':'创建员工',`<input type="hidden" name="id" value="${id}">${textField('姓名（唯一，不含空格或 @）','name',e.name,24)}${textField('职位','title',e.title,100)}<label>执行器<select name="harness">${db.harnesses.map(k=>`<option value="${k}" ${k===e.harness?'selected':''}>${harnessLabel(k)}</option>`).join('')}</select></label><label>模型 ID（可选）<input name="model" maxlength="192" value="${esc(e.model)}" placeholder="留空使用原生配置默认值"></label><small>填写执行器支持的模型 ID，保存后从下一条消息生效。</small><label>原生配置目录<select name="config_dir" required><option value="">选择已登记的目录</option>${resources().filter(isDirectory).map(r=>`<option value="${r.id}" ${r.id===(e.config_dir||db.defaults[e.harness||'pi'])?'selected':''}>${esc(r.name)}</option>`).join('')}</select></label><small>目录会挂载到 /harness-config，执行器直接读取模型与凭据。Pi、DSH 和 MiniMax Code 只读，Codex 可写以刷新登录。请只授权专用目录。</small>
 ${guideEditor('employees',body)}
 ${resourcePicker('employee',e)}
 ${id?db.rooms.filter(g=>!g.dm&&!g.archived&&Object.hasOwn(g.roles,id)&&g.resources?.length).map(g=>`<details class="resourcePicker"><summary>仅在群内可用 · ${esc(g.name)}</summary>${resourceSummary(g.resources)}</details>`).join(''):''}
 <label><input name="disabled" type="checkbox" ${e.disabled?'checked':''}> 停用员工</label>${area('私聊笔记 · 仅此员工的私聊和关联任务可用','note',e.note)}`,'employee')
 const picker=document.querySelector('select[name=harness]')
 picker.onchange=()=>{picker.form.elements.model.value="";picker.form.elements.config_dir.value=db.defaults[picker.value]||''}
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
function newTask(id,turn,code=false){
 const r=db.rooms.find(x=>x.id===Number(id))
 const ids=Object.keys(r?.roles||db.staff).filter(x=>!db.staff[x].disabled)
 if(code&&ids.length<2)return notify('请先添加两名可用的群成员')
 const owner=code?(ids.find(i=>i==='leo')||ids.find(i=>i!==r.lead)||ids[0]):turn?.target||r?.lead
 show(code?'在 ADX 中改代码':'新建子任务',`<input type="hidden" name="room" value="${id}">${r?`<p>关联会话 · ${label(r)}，本轮会引用近期消息和会话笔记。</p>`:''}
 ${textField('任务名称','title',turn?.message.slice(0,90),100)}
 ${area('要求与验收标准','details',turn?.reply.slice(0,4000),4000)}
 <label>执行者<select name="owner">${options(ids,owner)}</select></label>
 <label>独立复核<select name="reviewer">${code?'':'<option value="">无需复核，直接提交验收</option>'}${options(ids,code?ids.find(x=>x!==owner):'')}</select></label>
 ${code?textField('测试命令 · 仅在两个独立的 ADX 沙箱执行','command','node --test',1024):''}
 ${resourcePicker('task',{},r)}
 <label><input type="checkbox" name="memory"> 使用团队记忆</label><p>${code?'默认在独立工作区执行。指定主目录时会直接修改其中的文件。复核人只读复测。':'创建后手动开始。执行和复核均调用真实模型。'}</p>`,code?'coding':'draft',code?'开始执行':'创建任务')
}
function task(id){
 const t=db.tasks.find(x=>x.id===id),r=db.rooms.find(x=>x.id===t.input.room)
 const act=(k,n,cl='primary')=>btn('action',n,'',cl,k)
 show('T-'+id+' · '+names[t.stage],`<h2>${esc(t.input.title)}</h2><p>${user(t.input.owner)} 执行 · ${t.input.reviewer?user(t.input.reviewer)+' 复核':'直接验收'} · 第 ${t.attempt} 轮</p>
 ${r?btn('open','返回关联会话','chat','line',r.id):''}
 ${resourceSummary(t.input.resources)}
 ${(t.input.workspace||r?.workspace)?`<p>主工作目录 · ${esc(resourceName(t.input.workspace||r.workspace))}</p>`:'<p>会话工作区 · /work</p>'}
 <div class="pre">${esc(t.input.details||'未填写说明')}</div>
 ${t.feedback?'返工意见<div class="pre">'+esc(t.feedback)+'</div>':''}
 ${t.coding?`<div class="panel proof"><strong>ADX 测试记录</strong><div class="pre">${esc(t.coding.command)}</div>
 ${t.coding.attempts.map(p=>`<details><summary>第 ${p.attempt} 次 · ${p.phase} · 会话 ${p.session} · 退出码 ${p.exit}</summary><small>${esc(p.environment)}</small><div class="pre">${esc(p.stdout)}</div></details>`).join('')}</div>`:''}
 ${t.work?'交付 · Session '+t.work+'<div class="pre">'+esc(t.output)+'</div>':''}
 ${t.report?(t.review?'复核 · Session '+t.review:'执行信息')+'<div class="pre">'+esc(t.report)+'</div>':''}
 ${t.stage==='approval'?'<textarea class="field" maxlength="1000" id="feedback" placeholder="退回时填写意见"></textarea>':''}
 <footer data-attempt="${t.attempt}">${t.stage==='done'?btn('delivery','下载正文','','line',id)+btn('report','下载报告','','line',id):''}${t.stage==='approval'?act('return','退回返工','line')+act('accept','验收通过'):['todo','rework','failed'].includes(t.stage)?r?.archived?'请先恢复项目群':act('start',t.attempt?'重新执行':'开始执行'):btn('close','关闭')}</footer>`)
 selected=id
}
async function loadTurns(older=false){
 const n=++historySeq
 const items=await api('rooms/'+rid+'/messages'+(older?'?before='+turns[0].id:''))
 if(n!==historySeq||tab!=='chat')return
 if(older){more=items.length===50;turns=items.concat(turns)}
 else if(turns.length>50&&items.length){turns=turns.filter(x=>x.id<items[0].id).concat(items)}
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
 if(prev?.last!==r.last||prev?.pending!==r.pending||r.pending||force||JSON.stringify(old.tasks)!==JSON.stringify(next.tasks)){
 await loadTurns()
 if(tab==='chat')feed()
 }
 }else if(tab==='projects')drawCatalog()
 else if(['tasks','staff'].includes(tab)||(tab==='note'&&force))page()
 if(modal.open&&selected&&JSON.stringify(old.tasks.find(t=>t.id===selected))!==JSON.stringify(next.tasks.find(t=>t.id===selected)))task(selected)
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
document.addEventListener('input',e=>{
 if(e.target.id==='search'){filter=e.target.value;roomList()}
 if(e.target.id==='text')drafts[rid]=e.target.value
})
document.addEventListener('change',e=>{if(e.target.name==='member')leaders()})
document.addEventListener('keydown',e=>{
 if(e.target.id==='text'&&e.key==='Enter'&&!e.shiftKey&&!e.isComposing){
 e.preventDefault();if(!room().pending)$('#composer').requestSubmit()
 }
})
async function submit(f){
 const fd=new FormData(f),v=Object.fromEntries(fd)
 if(f.elements.guide)v.previous=f.elements.guide.defaultValue
 switch(f.getAttribute('id')){
 case 'composer':{
 const message=$('#text').value.trim(),id=rid
 if(!message||room().pending)return
 drafts[id]=$('#text').value
 if(message.startsWith('@')&&!Object.keys(room().roles).some(k=>db.staff[k].name.toLowerCase()===message.slice(1).split(/\s/)[0].toLowerCase()))return notify('请在开头使用 @成员名，再输入空格和消息')
 const file=$('#upload').files[0]
 if(file?.size>48000)return notify('请选择 12000 字以内的文本文件')
 const attachment=file?file.name+'\n'+await file.text():null
 if(attachment&&(attachment.includes('\0')||attachment.length>12000))return notify('附件须为含文件名 12000 字以内的纯文本')
 if(id!==rid)return
 return post('rooms/'+id+'/messages',{message,attachment,collaborate:!!v.collaborate},()=>{
 if(id===rid&&$('#upload'))$('#upload').value=''
 if(id===rid&&$('#text')?.value.trim()===message){drafts[id]='';$('#text').value=''}
 if($('#feed')&&rid===id)feed(true)
 })
 }
 case 'createResource':{
 const resource={name:v.name.trim(),kind:v.kind}
 if(v.kind==='directory'||v.kind==='skill')resource.source=[v.root,v.path.trim()].filter(Boolean).join('/')
 if(v.kind==='secret'){
   resource.source=v.source
   resource.value=v.value
 }
 return post('resources',resource,()=>notify('已添加资源，可在员工、群或任务中分配权限'))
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
 case 'coding':
 case 'draft':
 if(v.reviewer===v.owner)return notify('复核者需要与执行者不同')
 return post(f.id==='coding'?'coding':'tasks',{...v,resources:collectBindings(f),workspace:Number(v.workspace)||null,room:Number(v.room)||null,memory:!!v.memory},task)
 case 'memory':return post('memory',{note:v.note,previous:prior},()=>notify('已保存团队记忆'))
 }
}
function insert(text){
 $('#text').value=text;drafts[rid]=text;$('#text').focus()
}
async function click({act,id}){
 const n=Number(id)
 switch(act){
 case 'tab':tab=id;opened=false;if(innerWidth<=1000)side=false;page();if(tab==='chat'&&room()){await loadTurns();if(tab==='chat')feed()}break
 case 'stop':return post('sessions/'+n+'/interrupt',{},()=>notify('已请求停止本轮推理'))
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
 case 'coding':newTask(n,{message:$('#text')?.value.trim()||'',reply:$('#text')?.value.trim()||''},true);break
 case 'pause':case 'resume':return post('sessions/'+n+'/'+act,{})
 case 'delivery':
 case 'report':{
 const t=db.tasks.find(x=>x.id===n)
 const text=act==='delivery'?t.output||'':`# T-${n} ${t.input.title}\n\n${t.input.details||''}\n\n## 交付正文\n\n${t.output||''}\n\n## 复核与执行记录\n\n${t.report||'无'}\n`+(t.coding?`\n## ADX 测试记录\n\n${t.coding.command}\n\n${t.coding.attempts.map(p=>p.phase+' 会话 '+p.session+' '+p.environment+' exit '+p.exit+'\n'+p.stdout).join('\n\n')}`:'')
 const link=document.createElement('a')
 link.href=URL.createObjectURL(new Blob([text],{type:'text/markdown;charset=utf-8'}));link.download='T-'+n+'-'+act+'.md';link.click();setTimeout(()=>URL.revokeObjectURL(link.href),5000);break
 }
 case 'newTask':newTask(id);break
 case 'convert':newTask(rid,turns.find(t=>t.id===n));break
 case 'task':task(n);break
 case 'action':{
 const feedback=$('#feedback')?.value.trim()||''
 if(id==='return'&&!feedback)return notify('请填写返工意见')
 const key=selected
 return post('tasks/'+key,{action:id,attempt:Number($('dialog footer').dataset.attempt),feedback},()=>task(key))
 }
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
 setTimeout(poll,db?.rooms.some(r=>r.pending)||db?.tasks.some(t=>['running','review'].includes(t.stage))?1200:4000)
}
poll()

let activities=[]
const isActive=r=>['pending','cancelling','paused','pausing','resuming'].includes(r.status)
const stopButton=r=>['pending','paused'].includes(r.status)?(r.status==='paused'?btn('resume','继续','','line',r.session):btn('pause','暂停','','line',r.session))+btn('stop','停止推理','','line',r.session):''
function paintLive(){
 const box=$('#feed')
 if(tab!=='chat'||!box)return
 const end=box.scrollHeight-box.scrollTop-box.clientHeight<70
 for(const t of turns){
  if(t.reply)continue
  const r=activities.find(x=>x.request==='turn/'+t.id)
  if(!r||!$('#reply-'+t.id))continue
  if(t.failed&&r.status!=='cancelled')continue
  $('#reply-'+t.id).textContent=r.status==='cancelled'?'已停止本轮推理':r.text||'正在回复…'
  $('#progress-'+t.id).innerHTML=stopButton(r)
 }
 if(end)box.scrollTop=box.scrollHeight
}
function activityPage(){
 const labels={pausing:'请求暂停',paused:'已暂停',resuming:'恢复中',timed_out:'超时',pending:'推理中',done:'完成',unknown:'结果未知',cancelled:'已停止',cancelling:'正在停止'}
 const rows=activities.map(r=>`<article class="panel run"><div class="between"><strong>${user(r.agent.slice(5))} · ${esc(r.model)} </strong><span>${esc(labels[r.status]||r.status)} ${stopButton(r)}</span></div>
 <p>${stamp(r.started)} · 会话 ${r.session}</p>
 <small>${(r.elapsed_ms/1000).toFixed(1)} 秒　输入 ${r.input} / 输出 ${r.output} tokens　${r.cost_usd==null?'未配置价格':'$'+r.cost_usd.toFixed(6)}</small>
 <div class="trace">${r.tools.map(x=>`<div><b>${esc(x.name)}</b>　${esc(x.detail)}</div>`).join('')}</div><div>${esc(r.text)}</div></article>`).join('')
 main.innerHTML=`<section class="sheet"><div><h1>运行记录</h1><p>${activities.filter(isActive).length} 个推理正在进行</p>${rows||'暂无运行记录'}</div></section>`
}
const activityStream=new EventSource('/api/activity')
activityStream.onmessage=e=>{
 const next=JSON.parse(e.data)
 const finished=next.find(r=>!isActive(r)&&activities.some(x=>x.session===r.session&&x.request===r.request&&isActive(x)))
 activities=next
 if(tab==='activity')activityPage()
 else paintLive()
 if(finished&&!modal.open&&tab!=='chat')notify('会话 '+finished.session+(finished.status==='done'?' 已完成':' 已结束'))
}
