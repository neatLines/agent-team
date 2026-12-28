let automationRequest=0
async function automationPage(id=rid){
 const request=++automationRequest
 const current=db.rooms.find(r=>r.id===id)
 if(!current)return
 const path='automation/'+id
 let data
 try{data=await api(path)}catch(e){notify(e.message);return}
 if(request!==automationRequest||tab!=='automation')return
 const {notes,rules,jobs}=data
 const states={queued:'排队中',running:'进行中',interrupted:'发送状态未知',cancelled:'已取消',done:'已提炼',failed:'失败',sent:'已发消息'}
 const button=(action,text,key=0,cls='line')=>`<button type="button" class="${cls}" data-auto="${action}" data-key="${key}">${text}</button>`
 main.innerHTML=`<section class="sheet"><div id="automation">
 <div class="between"><h1>自动化</h1>${button('refresh','刷新')}</div>
 <label>作用会话<select id="auto-room">${db.rooms.map(r=>`<option value="${r.id}" ${r.id===id?'selected':''}>${label(r)}${r.archived?' · 已归档':''}</option>`).join('')}</select></label>
 <div class="panel"><div class="between"><h2>会话记忆 · ${notes.length}</h2>${button('extract','手动提炼',0,'primary')}</div>
 <p>每 10 轮、任务验收和会话归档时自动提炼。发送「记住：主题=新值」覆盖同一主题，「忘记：主题」清除记忆。自动提炼的记忆 90 天后过期，手动指定的常用记忆长期保留。</p>
 ${notes.map(n=>`<article><small>${n.pinned?'常用 · ':''}${esc(n.source)}${n.expires?' · 到期 '+stamp(n.expires):''}</small><div>${esc(n.body)}</div>
 <footer>${button('edit','编辑',n.id)}${button('delete','删除',n.id)}</footer></article>`).join('')||'<small>还没有记忆</small>'}</div>
 <div class="panel"><h2>主动汇报</h2><p>${current.archived?'会话已归档，暂停发送。':'按规则向负责人发送消息，或用 @姓名 指定成员。每次回复都会使用模型额度。'}</p>
 ${rules.map(r=>`<article><small>${r.seconds?'每 '+r.seconds/60+' 分钟'+(current.archived?'':' · 下次 '+stamp(r.due)):'任务验收后'}</small><div>${esc(r.message)}</div><footer>${button('remove','删除规则',r.id)}</footer></article>`).join('')}
 ${current.archived?'':`<form><div class="row"><label>触发条件<select name="kind"><option value="timer">固定间隔</option><option value="accept">任务验收后</option></select></label>
 <label>间隔（分钟）<input type="number" name="minutes" min="1" max="525600" value="1440" required></label></div>
 <label>汇报要求<textarea name="message" required rows="3" maxlength="2000" placeholder="请概括最近进展和需要我决策的事项"></textarea></label><footer><button class="primary">添加规则</button></footer></form>`}
 </div><div class="panel"><h2>最近记录</h2>
 ${jobs.map(j=>`<article class="between"><span>${esc(j.source)}${j.rule?' · 汇报':''}<br><small>${stamp(j.stamp)}</small></span><span class="badge">${esc(states[j.state])}</span></article>`).join('')||'<p>暂无记录</p>'}</div>
 </div></section>`
 const root=$('#automation')
 $('#auto-room').onchange=e=>automationPage(Number(e.target.value))
 let saving=false
 async function save(payload){
 if(saving)return
 saving=true
 try{await api(path,payload);if(root.isConnected&&request===automationRequest)await automationPage(id)}
 catch(e){notify(e.message)}
 finally{saving=false}
 }
 const form=root.querySelector('form')
 if(form){
 form.elements.kind.onchange=()=>{form.elements.minutes.disabled=form.elements.kind.value==='accept'}
 form.onsubmit=e=>{
 e.preventDefault();e.stopPropagation()
 save({action:'rule',seconds:form.elements.minutes.disabled?0:Number(form.elements.minutes.value)*60,message:form.elements.message.value})
 }
 }
 root.onclick=e=>{
 const target=e.target.closest('[data-auto]')
 if(!target)return
 const {auto:action,key}=target.dataset
 const payload={action,id:Number(key)}
 if(action==='refresh')return automationPage(id)
 if(action==='edit'){
 payload.text=prompt('编辑后保存为常用记忆，最多 600 字',notes.find(n=>n.id===payload.id).body)
 if(!payload.text)return
 }
 if(['delete','remove'].includes(action)&&!confirm('确认删除这一项？'))return
 save(payload)
 }
}

function meetingCard(t){
 const upstream=Array.from(t.input.details.matchAll(/^上游交付 T-(\d+)（/gm),m=>Number(m[1]))
 const links=upstream.map(id=>db.tasks.find(x=>x.id===id&&x.input.room===t.input.room)).filter(Boolean)
 const excerpt=t.output?t.output.slice(0,380)+(t.output.length>380?'…':''):''
 return `<div class="meeting-card">${taskCard(t)}
 ${links.length?`<div class="handoff">接收交付 ${links.map(x=>btn('task','T-'+x.id,'','',x.id)).join('')}</div>`:''}
 ${t.report?`<div class="consult">${esc(t.report)}</div>`:''}
 ${excerpt?`<div class="delivery">${esc(excerpt)}</div>`:''}</div>`
}

document.addEventListener('click',e=>{
 const button=e.target.closest('[data-act=quote]')
 const input=$('#text')
 if(!button||!input)return
 const t=turns.find(item=>item.id===Number(button.dataset.id))
 if(!t?.reply)return
 const quote='「引用 '+db.staff[t.target].name+' · 消息 #'+t.id+'」\n'+t.reply.split('\n').map(line=>'> '+line).join('\n')+'\n'
 const text=input.value+(input.value?'\n':'')+quote
 if(text.length>input.maxLength)return notify('引用内容超过消息长度上限')
 insert(text)
 input.setSelectionRange(text.length,text.length)
})
