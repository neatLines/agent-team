'use strict'
const $=selector=>document.querySelector(selector)
const esc=x=>String(x??'').replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;').replaceAll("'","&#39;")
const fmt=n=>n==null?'—':n.toLocaleString('zh-CN')
const seconds=ms=>ms==null?'—':(ms/1000).toFixed(1)+' s'
const date=t=>new Date(t*1000).toLocaleString('zh-CN',{month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',hour12:false})
const sum=xs=>xs.length&&xs.every(x=>x!=null)?xs.reduce((a,b)=>a+b,0):null
const flag=(text,cls='')=>`<span class="tag ${cls}">${esc(text)}</span>`
const btn=(act,text,id='',cls='',disabled=false)=>`<button type="button" data-act="${act}" data-id="${id}" class="${cls}" ${disabled?'disabled':''}>${esc(text)}</button>`
const labels={running:'执行中',completed:'已完成',interrupted:'已中断',stopped:'已停止',waiting:'待执行',skipped:'未执行',passed:'通过',failed:'未通过',unknown:'结果未知',error:'执行错误',timed_out:'超时',cancelled:'已取消'}
const types={javascript:'代码测试',text:'文本匹配',json:'JSON 结构'}
const modal=$('dialog')
let db,active=0,tab='runs',busy=false,timer,errorTimer,version=0
const agentName=i=>'V'+(i+1)+' · '+db.agents[i].name
const options=(items,current)=>items.map(([id,text])=>`<option value="${esc(id)}" ${String(id)===String(current)?'selected':''}>${esc(text)}</option>`).join('')
function link(tab,id){return '#'+tab+(id==null?'':'/'+(id+1))}
function toast(message){
 $('#notice').textContent=message;$('#notice').hidden=false
 clearTimeout(timer);timer=setTimeout(()=>$('#notice').hidden=true,4400)
}
async function api(path,body){
 const res=await fetch('/api/'+path,body?{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}:{cache:'no-store'})
 if(!res.ok)throw Error((await res.text()).slice(0,300)||'请求失败')
 return res.json()
}
function counted(row){return ['passed','failed'].includes(row.verdict?.kind)}
function totals(rows){
 const done=rows.filter(r=>r.verdict),scored=done.filter(counted),passed=scored.filter(r=>r.verdict.kind==='passed').length
 const turns=done.flatMap(r=>r.turns)
 const tokens=sum(turns.map(t=>sum([t.usage.input_tokens,t.usage.output_tokens])))
 return {count:scored.length,passed,errors:done.length-scored.length,rate:scored.length?Math.round(100*passed/scored.length):null,
         ms:sum(done.map(r=>r.elapsed_ms)),tokens:turns.length&&done.every(counted)?tokens:null,tools:sum(done.map(r=>r.tool_calls))}
}
function diff(rows){
 if(rows.length!==2||!rows.every(counted))return '—'
 if(rows[0].verdict.kind===rows[1].verdict.kind)return '持平'
 return rows[1].verdict.kind==='passed'?'提升':'退化'
}
function verdict(row,status){
 const kind=row.verdict?.kind||(status!=='running'?'skipped':row.session?'running':'waiting')
 return flag(labels[kind],kind)
}
function history(){
 return `<aside><div class="split"><h3>测评记录</h3><small>${db.runs.length}</small></div>${db.runs.map((r,i)=>
 `<a href="${link('runs',i)}" class="history ${i===active?'selected':''}"><div class="split"><small>#${String(i+1).padStart(3,'0')}</small><i class="dot ${r.status}"></i></div><strong>${esc(db.suites[r.suite].name)}</strong><div class="split"><small>${date(r.started)}</small><small>${r.agents.map(x=>'V'+(x+1)).join(' / ')}</small></div></a>`).reverse().join('')}</aside>`
}
function metric(label,value,hint=''){
 return `<div class="metric" title="${esc(hint)}"><small>${label}</small><b>${value}</b></div>`
}
function scores(run,i){
 const rows=run.rows.filter(x=>x.agent===i),t=totals(rows),agent=db.agents[i]
 const tools=t.tools==null?'—':fmt(t.tools)
 const size=t.rate??0
 const known=[...new Set(rows.flatMap(x=>x.turns.map(t=>t.model)).filter(Boolean))]
 return `<article class="score"><div class="split"><div><h3>${esc(agentName(i))} ${db.baseline===i?flag('当前基线','passed'):''}</h3>
 <p class="mono">${esc([agent.adapter,known.join(' / ')||agent.model||'默认模型',agent.reasoning_effort].filter(Boolean).join(' · '))}</p></div>${btn('agent','配置',i,'link')}</div>
 <div class="numbers"><div class="rate">${t.rate==null?'—':t.rate+'%'}</div><span>通过 ${t.passed} / ${t.count} 道有效题</span>${t.errors?flag(t.errors+' 未计分','error'):''}</div>
 <div class="track"><i style="width:${size}%"></i></div>
 <div class="metrics">${metric('总耗时',seconds(t.ms),'逐题累计，包含环境准备和释放')+metric('Tokens',fmt(t.tokens),'输入和输出合计，统计不完整时显示横线')+metric('工具调用',tools,'按 SDK 工具事件统计')}</div>
 ${run.status==='completed'&&t.passed<t.count?btn('improve','根据错题改进指令',i,'improve',!!db.job):''}</article>`
}
function proposal(p){
 const v=p.trial.verdict
 const error=v?.detail||labels[v?.kind]
 return `<div class="proposal split"><div><small>RSI · 来自 V${p.from+1}</small><h3>${p.candidate!=null?esc(agentName(p.candidate)):'未生成版本 · '+esc(error)}</h3></div>
 ${p.candidate==null?'':`<div class="actions">${btn('agent','查看指令',p.candidate)+btn('retest','对比复测',p.candidate,'primary',!!db.job)}</div>`}</div>`
}
function exportData(r){
 const ids=[...new Set([...r.agents,...r.proposals.map(p=>p.candidate).filter(i=>i!=null)])]
 return {run:r,suite:db.suites[r.suite],agents:Object.fromEntries(ids.map(j=>[j,db.agents[j]])),
         summary:Object.fromEntries(r.agents.map(j=>[j,totals(r.rows.filter(x=>x.agent===j))]))}
}
function report(){
 const r=db.runs[active],suite=db.suites[r.suite],pair=r.agents.length===2
 const groups=suite.cases.map((_,k)=>r.rows.filter(row=>row.case===k))
 const changes=groups.map(diff)
 const current=db.job?.run===active
 const canAdopt=pair&&r.status==='completed'&&r.agents[0]===db.baseline&&r.rows.every(counted)
 const kind=current&&db.job.improve!=null?'改进指令中':labels[r.status]
 const rows=groups.map((group,k)=>{
   const q=suite.cases[k]
   const detail=pair?flag(changes[k],changes[k]==='提升'?'passed':changes[k]==='退化'?'failed':''):seconds(group[0].elapsed_ms)
   return `<tr data-act="case" data-id="${k}"><td><button type="button" class="link">${esc(q.name)}</button><small>${types[q.judge.kind]} · ${q.messages.length} 轮</small></td>
     ${group.map(row=>`<td>${verdict(row,r.status)}${row.cleanup_error?'<small>环境释放待检查</small>':''}</td>`).join('')}<td>${detail}</td><td>›</td></tr>`
 }).join('')
 return `<div class="layout">${history()}<section>
 <div class="split heading"><div><div class="eyebrow">测评 #${String(active+1).padStart(3,'0')}　/　${date(r.started)}</div><h1>${esc(suite.name)}</h1></div>
 <div class="actions">${flag(kind,current?'running':r.status)}${current?btn('stop',db.job.cancel?'停止中…':'停止',active,'danger',db.job.cancel):btn('repeat','再次测评',active,'',!!db.job)}${btn('export','导出 JSON',active)}</div></div>
 ${current?`<p class="progress">${db.job.improve!=null?'正在用独立会话分析答错样本':`已完成 ${r.rows.filter(x=>x.verdict).length} / ${r.rows.length} 个任务`}</p>`:''}
 <div class="cards ${pair?'pair':''}">${r.agents.map(i=>scores(r,i)).join('')}</div>
 <section class="records"><div class="split"><h2>逐题结果</h2><small>${pair?['提升','退化','持平'].map(x=>x+' '+changes.filter(y=>y===x).length).join('　'):'点击题目查看对话和判分'}</small></div>
 <div class="scroll"><table><thead><tr><th>题目</th>${r.agents.map(i=>'<th>V'+(i+1)+'</th>').join('')}<th>${pair?'变化':'耗时'}</th><th></th></tr></thead><tbody>${rows}</tbody></table></div>
 </section>
 <div class="split foot"><small>执行错误、超时和结果未知不计入通过率。缺失用量显示为 —</small>${canAdopt?btn('promote','采用 V'+(r.agents[1]+1)+' 为基线',active,'primary'):''}</div>
 ${r.proposals.map(proposal).join('')}
 ${r.status==='completed'&&!r.rows.some(x=>x.verdict?.kind==='failed')?`<p class="rsi">指令改进 · 本轮没有答错的样本。可换一套未参与调优的题目，复核表现。</p>`:''}
 </section></div>`
}
function library(){
 const agents=tab==='agents'
 const items=agents?db.agents:db.suites
 return `<div class="split heading"><div><div class="eyebrow">${agents?'AGENTS':'DATASETS'}</div><h1>${agents?'Agent 版本':'题集'}</h1></div>${agents?btn('agent','＋ 新建版本','new'):btn('suite','＋ 新建题集','new')}</div>
 <div class="catalog">${items.map((item,i)=>`<article>
 <div class="split">${flag(agents?'V'+(i+1):item.cases.length+' 道题')}${agents&&i===db.baseline?flag('当前基线','passed'):''}</div>
 <h2>${esc(item.name)}</h2>
 ${agents?`<p>${esc([item.adapter,item.model||'默认模型',item.reasoning_effort].filter(Boolean).join(' · '))}</p><p class="excerpt">${esc(item.instructions||'使用执行器默认指令')}</p>`:`<p class="excerpt">${esc(item.cases.map(q=>q.name).join('、'))}</p><p>${[...new Set(item.cases.map(q=>types[q.judge.kind]))].join(' · ')}</p>`}
 <div class="actions">${btn(agents?'agent':'suite','查看与复制',i)+btn(agents?'withAgent':'withSuite','发起测评',i,'link',!!db.job)}</div></article>`).join('')}</div>`
}
function paint(){
 if(!db)return
 const [where,id]=location.hash.slice(1).split('/')
 tab=['agents','suites'].includes(where)?where:'runs'
 active=db.runs[Number(id)-1]?Number(id)-1:db.runs.length-1
 document.querySelectorAll('nav a').forEach(a=>a.classList.toggle('active',a.hash==='#'+tab))
 $('[data-act=new]').disabled=!!db.job
 $('#status').innerHTML=db.job?`<a href="${link('runs',db.job.run)}">● 任务进行中</a>`:'<i class="dot completed"></i> 服务就绪'
 $('#page').innerHTML=tab!=='runs'?library():active>=0?report():`<article class="empty"><div class="eyebrow">AGENT EVAL</div><h1>开始第一次测评</h1><p>选择题集和 Agent 版本，查看每道题的结果、耗时和用量。</p>${btn('new','新建测评','','primary')}</article>`
}
function dialog(title,html,action,label){
 modal.innerHTML=`<form id="${action||'view'}"><div class="split"><h2 id="title">${esc(title)}</h2>${btn('close','关闭','','link')}</div>${html}<p id="error"></p>${action?`<footer>${btn('close','取消')}<button class="primary" type="submit">${label}</button></footer>`:''}</form>`
 if(!modal.open)modal.showModal()
 modal.scrollTop=0
}
function create(suite=0,a=db.baseline,b=''){
 const people=db.agents.map((_,i)=>[i,agentName(i)])
 dialog('新建测评',`<label>题集<select name="suite">${options(db.suites.map((s,i)=>[i,s.name+' · '+s.cases.length+' 题']),suite)}</select></label>
 <label>基线版本<select name="first">${options(people,a)}</select></label>
 <label>候选版本<select name="second">${options([['','仅测基线'],...people],b)}</select></label>
 <div class="note" id="estimate"></div>`,'runs','开始测评')
 estimate()
}
function estimate(){
 const f=$('#runs')
 if(!f)return
 const suite=db.suites[Number(f.elements.suite.value)]
 const variants=f.elements.second.value===''?1:2
 const n=suite.cases.reduce((count,q)=>count+q.messages.length,0)
 const same=f.elements.first.value===f.elements.second.value
 $('#estimate').textContent=same?'请选择不同的两个版本。':`${suite.cases.length*variants} 个独立会话，计划发送 ${n*variants} 条消息。将调用真实模型，逐题执行。`
 f.querySelector('[type=submit]').disabled=same
}
function editAgent(i){
 const spec=db.agents[i]||{name:'',instructions:'',model:'',adapter:Object.keys(db.adapters)[0],reasoning_effort:''}
 const edit=i!=='new'
 dialog(edit?'V'+(Number(i)+1)+' · 查看与复制':'新建 Agent 版本',`
 <label>名称<input name="name" required maxlength="80" value="${esc(spec.name)}"></label>
 <div class="two"><label>执行器<select name="adapter">${options(Object.keys(db.adapters).map(k=>[k,({codex:'Codex',dsh:'DSH',mcode:'MiniMax Code'})[k]||k]),spec.adapter)}</select></label>
 <label>推理强度<select name="reasoning_effort"></select></label></div>
 <label>模型<input name="model" placeholder="使用执行器默认模型" maxlength="192" value="${esc(spec.model)}"></label>
 <label>工作指令<textarea name="instructions" rows="8" placeholder="在执行器默认指令的基础上补充要求">${esc(spec.instructions)}</textarea></label>
 <small>保存会创建独立版本，不影响历史测评或 Team 中的员工。</small>`,'agents','保存为新版本')
 efforts(spec.reasoning_effort)
}
function efforts(value=''){
 const f=$('#agents').elements
 f.reasoning_effort.innerHTML=options([['','默认'],...db.adapters[f.adapter.value].map(k=>[k,k])],value)
}
function editSuite(i){
 const suite=db.suites[i]||{name:'新题集',cases:[{name:'示例',messages:['只输出 42'],judge:{kind:'text',expected:'42'}}]}
 dialog(i==='new'?'新建题集':'查看与复制题集',`<p>每道题的消息在同一个会话内依次发送。最后一轮按 text、json 或 javascript 判分。</p>
 <label>导入 JSON 文件<input type="file" id="file" accept=".json,application/json"></label>
 <label>题集 JSON<textarea class="mono" rows="16" spellcheck="false" required name="body">${esc(JSON.stringify(suite,null,2))}</textarea></label>
 <div class="split"><small>保存为新题集，保留原始版本。</small>${btn('downloadSuite','下载 JSON','','link')}</div>`,'suites','保存题集')
}
function showCase(i){
 const r=db.runs[active],q=db.suites[r.suite].cases[i]
 dialog(q.name,`<p>${types[q.judge.kind]} · ${q.messages.length} 轮</p>
 <details><summary>查看判分规则和测试数据</summary><pre>${esc(JSON.stringify(q.judge,null,2))}</pre></details>${r.rows.filter(row=>row.case===i).map(row=>{
    const detail=row.verdict?.detail
    return `<section class="detail"><div class="split"><h3>${esc(agentName(row.agent))}</h3>${verdict(row,r.status)}</div>
    <p>耗时 ${seconds(row.elapsed_ms)} · 工具调用 ${fmt(row.tool_calls)}</p>
    ${detail?`<div class="errorbox">${esc(Array.isArray(detail)?detail.join('、'):detail)}</div>`:''}
    ${row.cleanup_error?'<p class="errorbox">沙箱释放失败，请检查 ADX 和本地绑定。</p>':''}
    ${row.solution!=null?`<details><summary>最终代码 · solution.mjs</summary><pre>${esc(row.solution)}</pre></details>`:''}
    ${q.messages.map((m,n)=>{
     const t=row.turns[n]
     return `<h4>第 ${n+1} 轮</h4><pre>${esc(m)}</pre>${t?`<small>${esc(t.model)} · 输入 ${fmt(t.usage.input_tokens)} · 输出 ${fmt(t.usage.output_tokens)} tokens · ${seconds(t.duration_ms)}</small><pre class="reply">${esc(t.answer)}</pre>`:''}`
    }).join('')}</section>`
 }).join('')}`)
}
function download(name,obj){
 const a=document.createElement('a')
 a.href=URL.createObjectURL(new Blob([JSON.stringify(obj,null,2)],{type:'application/json'}))
 a.download=name+'.json';a.click();setTimeout(()=>URL.revokeObjectURL(a.href),1000)
}
async function refresh(){
 const ticket=++version,next=await api('state')
 if(ticket!==version)return
 const changed=JSON.stringify(db)!==JSON.stringify(next)
 db=next
 if(changed||errorTimer){paint();errorTimer=false}
}
async function send(path,body){
 if(busy)return
 busy=true
 const submit=modal.querySelector('[type=submit]')
 if(submit)submit.disabled=true
 try{
  const id=await api(path,body)
  modal.close()
  if(path==='runs')location.hash=link('runs',id)
  if(['agents','suites'].includes(path))location.hash=link(path)
  await refresh()
  if(path==='improve')toast('正在生成候选指令，完成后可在本次结果中查看。')
  if(path==='promote')toast('已更新默认基线')
 }finally{busy=false;if(submit)submit.disabled=false}
}
function action(act,id){
 const i=Number(id),r=db.runs[active]
 switch(act){
 case 'new':return create()
 case 'case':return showCase(i)
 case 'agent':return editAgent(id)
 case 'suite':return editSuite(id)
 case 'close':return modal.close()
 case 'repeat':return create(r.suite,...r.agents)
 case 'retest':return create(r.suite,r.proposals.find(p=>p.candidate===i).from,i)
 case 'withAgent':return create(0,db.baseline,i===db.baseline?'':i)
 case 'withSuite':return create(i)
 case 'improve':
   if(confirm('使用该版本的模型分析错题，生成一个新版本？评分标准答案不会发给改进会话。'))return send('improve',{run:active,agent:i})
   break
 case 'stop':return send('stop',{run:active})
 case 'promote':
   if(confirm('采用 '+agentName(r.agents[1])+' 作为新测评的默认基线？Team 配置不会改变。'))return send('promote',{run:active})
   break
 case 'export':return download('evaluation-'+(active+1),exportData(r))
 case 'downloadSuite':return download('suite',JSON.parse($('#suites').elements.body.value))
 }
}
function problem(e){
 if(modal.open)$('#error').textContent=e.message
 else toast(e.message)
}
document.addEventListener('click',e=>{
 const b=e.target.closest('[data-act]')
 if(b&&!busy)Promise.resolve().then(()=>action(b.dataset.act,b.dataset.id)).catch(problem)
})
modal.addEventListener('change',async e=>{
 if(e.target.name==='adapter')efforts()
 if(e.target.id==='file'&&e.target.files.length){
  try{$('#suites').elements.body.value=await e.target.files[0].text()}catch(err){problem(err)}
 }
 estimate()
})
modal.addEventListener('submit',async e=>{
 e.preventDefault()
 try{
  const f=e.target,data=Object.fromEntries(new FormData(f))
  if(f.id==='runs')return await send('runs',{suite:Number(data.suite),agents:[Number(data.first),...(data.second===''?[]:[Number(data.second)])]})
  if(f.id==='suites')return await send('suites',JSON.parse(data.body))
  if(f.id==='agents')return await send('agents',data)
 }catch(err){problem(err)}
})
window.addEventListener('hashchange',()=>{if(modal.open)modal.close();paint()})
async function poll(){
 try{if(!busy)await refresh()}catch{errorTimer=true;$('#status').textContent='连接中断，正在重试'}
 setTimeout(poll,db?.job?1300:6000)
}
poll()
