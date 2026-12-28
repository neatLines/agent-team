const resourceKinds={managed:'托管目录',directory:'外部目录',secret:'凭据',skill:'技能'}
const isDirectory=item=>['managed','directory'].includes(item.kind)
const resourceModes={readonly:'只读',shared:'读写',use:'使用'}
const resources=()=>db.resources||[]
const resourceTarget=item=>item.kind==='secret'?item.target+'/value':item.target
const resourceById=id=>resources().find(item=>item.id===Number(id))
const resourceName=id=>resourceById(id)?.name||'资源 #'+id
const resourceSummary=bindings=>(bindings||[]).map(b=>`<p>${esc(resourceName(b.id))} · ${esc(resourceModes[b.mode])}</p>`).join('')

const isConfig=item=>isDirectory(item)&&(Object.values(db.defaults).includes(item.id)||Object.values(db.staff).some(e=>e.config_dir===item.id))

function resourcePicker(scope,data={},group=null){
 const assigned=new Set((data.resources||[]).map(x=>x.id))
 const items=resources().filter(item=>assigned.has(item.id)||!isConfig(item))
   .sort((a,b)=>Number(assigned.has(b.id))-Number(assigned.has(a.id)))
 const auto='<p>'+({employee:'自动创建个人目录 /personal，随员工跨群使用。',group:'自动创建群共享目录 /shared，成员各自使用独立的 /work。',task:'每个执行会话自动获得 /work，复核人通过 /delivery 只读查看交付。'}[scope])+'</p>'
 if(!items.length)return auto+(group?.workspace?'<p>沿用群主目录 · '+esc(resourceName(group.workspace))+'</p>':'')
 const modes=data.resources||[]
 const scopeLabel={employee:'员工附加资源',group:'群附加资源',task:'本次任务附加资源'}[scope]
 const title=group?.workspace?'沿用群目录 · '+resourceName(group.workspace):'会话工作区 · /work'
 return auto+`<details open class="resourcePicker"><summary>${scopeLabel} · 已分配 <span data-count>${assigned.size}</span></summary>
 ${scope==='employee'?'<small>直接分配给员工，私聊和群聊均可用。群授权仅在对应群内生效。</small>':''}
 ${scope==='task'&&group?.resources?.length?`<small>群已分配 · ${group.resources.map(x=>esc(resourceName(x.id))+'（'+resourceModes[x.mode]+'）').join('、')}</small>`:''}
 <div class="resourceChoices">${items.map(item=>{
  const mode=modes.find(x=>x.id===item.id)?.mode
  const choices=!isDirectory(item)?['use']:['readonly','shared']
  return `<label><span>${esc(item.name)}<small>${esc(resourceKinds[item.kind])} · ${esc(resourceTarget(item))}</small></span>
  <select data-resource="${item.id}" aria-label="${esc(item.name)} 访问方式"><option value="">不分配</option>
  ${choices.map(k=>`<option value="${k}" ${mode===k?'selected':''}>${resourceModes[k]}</option>`).join('')}</select></label>`
 }).join('')}</div>
 ${scope==='employee'||!items.some(isDirectory)?'':`<label>主工作目录<select name="workspace" data-current="${data.workspace||''}"><option value="">${esc(title)}</option></select></label>
 <small>如需直接修改已有项目，请选读写目录。</small>`}
 <p>其他来源的授权仍有效。目录重复授权时只读优先，读写会直接修改原文件。</p>
 ${items.some(r=>r.kind==='secret')?'<p>授权后，员工和沙箱进程可读取凭据。每个变量名只能分配一份凭据。</p>':''}
 </details>`
}

function collectBindings(form){
 return [...form.querySelectorAll('[data-resource]')].filter(el=>el.value).map(el=>({id:+el.dataset.resource,mode:el.value}))
}
function refreshPrimary(form){
 const primary=form.querySelector('[name=workspace]')
 if(!primary)return
 const keep=primary.dataset.current||primary.value
 delete primary.dataset.current
 primary.length=1
 for(const {id} of collectBindings(form)){
   const item=resourceById(id)
   if(item&&isDirectory(item)){
     primary.add(new Option(item.name,String(id),false,String(id)===keep))
   }
 }
}
document.addEventListener('change',event=>{
 if(event.target.matches('[data-resource]')){
  const form=event.target.form
  form.querySelector('[data-count]').textContent=collectBindings(form).length
  refreshPrimary(form)
 }
})

function projectsPage(){
 main.innerHTML=`<section class="sheet projects"><div>
 <div class="between"><h1>资源</h1>${btn('createResource','添加资源','plus','primary')}</div>
 <p>个人目录 /personal、群共享目录 /shared 和会话工作区 /work 自动挂载。可为员工、群和任务额外分配目录、凭据或技能。</p>
 <div id="catalog"></div>
 <div class="between"><h2>项目群</h2>${btn('group','新建任务群','plus','line')}</div>
 <div id="groupCatalog"></div></div></section>`
 drawCatalog()
}
function drawCatalog(){
 const catalog=$('#catalog')
 if(!catalog)return
 const groups=db.rooms.filter(r=>!r.dm)
 const cards=resources().map(item=>{
   const uses=xs=>xs.filter(x=>x.config_dir===item.id||x.resources?.some(b=>b.id===item.id)).length
   const config=isConfig(item)
   const extra=[...Object.values(db.staff),...groups,...db.tasks.map(t=>t.input)].some(x=>x.resources?.some(b=>b.id===item.id))
   return `<article class="panel resourceCard">
     <small>${icon('projects')} ${config?'原生配置目录':resourceKinds[item.kind]}</small>
     <h2>${esc(item.name)}</h2>
     <dl><dt>${item.kind==='secret'?'变量名':'来源'}</dt><dd>${esc(item.source||'Team 托管')}</dd>
     ${config?'<dt>原生配置</dt><dd><code>/harness-config</code></dd>':''}
     ${!config||extra?`<dt>沙箱路径</dt><dd><code>${esc(resourceTarget(item))}</code></dd>`:''}</dl>
     <footer><small>${uses(Object.values(db.staff))} 位员工 · ${uses(groups)} 个群 · ${uses(db.tasks.filter(t=>t.stage!=='done').map(t=>t.input))} 项未完成任务</small>
     ${btn('unregister',item.kind==='secret'?'删除凭据':'解除注册','','line',item.id)}</footer></article>`
 }).join('')
 catalog.innerHTML=cards?`<div class="resourceCards">${cards}</div>`:'<p class="panel">暂无附加资源。可以创建托管目录、注册外部目录、技能或添加凭据。</p>'
 $('#groupCatalog').innerHTML=groups.length?`<div class="resourceCards">${groups.map(g=>`<article class="panel resourceCard">
 <h2>${esc(g.name)}${g.archived?' · 已归档':''}</h2>
 <p>群共享 · <code>/shared</code></p>${resourceSummary(g.resources)}
 <footer><small>主目录 · ${g.workspace?esc(resourceName(g.workspace)):'/work'}</small>${btn('group','分配资源','pen','line',g.id)}</footer>
 </article>`).join('')}</div>`:'<p>新建任务群后，可为全体成员分配资源。</p>'
}
function createResource(){
 const roots=db.roots||[]
 show('添加资源',`${textField('资源名称','name','',80)}
 <label>类型<select name="kind"><option value="managed">创建托管目录</option><option value="directory">注册外部目录</option><option value="skill">注册技能</option><option value="secret">添加凭据</option></select></label>
 <div id="resourceOrigin"><label>允许访问的根目录<select name="root">${roots.map(root=>`<option>${esc(root)}</option>`).join('')}</select></label>
 <label>相对路径<input name="path" maxlength="200" placeholder="例如 projects/demo，留空会注册整个根目录"></label></div>
 <div id="resourceSecret" hidden>
 <label>环境变量名<input name="source" placeholder="GH_TOKEN" required pattern="[A-Z_][A-Z0-9_]*" autocomplete="off" spellcheck="false"></label>
 <small>使用大写字母、数字和下划线，不能以数字开头。</small>
 <label>凭据值<input name="value" type="password" required autocomplete="new-password" spellcheck="false"></label>
 </div>
 <p id="resourceHelp"></p>
 <small id="directoryNote">目录中的文件可能进入模型请求和会话历史。请避免授权含有密钥的目录。</small>`,'createResource','创建')
 const f=$('#createResource'),submit=f.querySelector('.primary')
 const value=f.elements.value
 modal.addEventListener('close',()=>{value.value=''},{once:true})
 function changed(){
   const skill=f.elements.kind.value==='skill',external=skill||f.elements.kind.value==='directory',secret=f.elements.kind.value==='secret'
   f.elements.path.required=skill
   f.elements.path.placeholder=skill?'例如 skills/code-review':'例如 projects/demo，留空会注册整个根目录'
   $('#resourceSecret').hidden=!secret
   $('#directoryNote').hidden=secret
   f.elements.source.disabled=value.disabled=!secret
   if(!secret)value.value=''
   $('#resourceOrigin').hidden=!external
   submit.disabled=external&&!roots.length
   submit.textContent=external?'注册':secret?'添加':'创建'
   if(skill){
     $('#resourceHelp').textContent=roots.length?'选择包含 SKILL.md 的单个技能目录。分配「使用」后，执行器可自动发现该技能。技能文件以只读方式挂载。':'请先在服务端配置 TEAM_RESOURCE_ROOTS。'
     return
   }
   if(secret){
     $('#resourceHelp').textContent='授权后，沙箱可读取凭据文件，Shell 将获得同名环境变量。页面不回显已保存的值。请只用短期、低权限凭据，切勿在对话中粘贴原值。'
     return
   }
   $('#resourceHelp').textContent=external?(roots.length?'注册已有目录。授权读写后，员工可以直接修改或删除其中的文件。':'请先在服务端配置 TEAM_RESOURCE_ROOTS。'):'Team 会创建空目录。当前开发部署会清空托管目录，重要文件请放在外部目录。'
 }
 f.elements.kind.onchange=changed
 changed()
}
async function unregister(id){
 const item=resourceById(id)
 if(!item)return
 const secret=item.kind==='secret'
 if(!confirm(secret?'删除凭据「'+item.name+'」和保存的值？如需撤销令牌，请在签发处操作。':'解除「'+item.name+'」的注册？本次操作会保留目录中的文件。'))return
 busy=true
 try{
   const res=await fetch('/api/resources/'+id,{method:'DELETE'})
   if(res.status===409)throw Error('资源仍在使用，请先解除员工和群的关联，并完成使用该资源的任务。')
   if(!res.ok)throw Error('操作失败，请刷新后重试')
   await refresh(true)
   notify(secret?'凭据已删除':'已解除注册')
 }finally{busy=false}
}
