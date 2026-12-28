let automationRequest=0
async function automationPage(id=rid){
 const request=++automationRequest
 const current=db.rooms.find(r=>r.id===id)
 if(!current)return
 const path='automation/'+id
 let data
 try{data=await api(path)}catch(e){notify(e.message);return}
 if(request!==automationRequest||tab!=='automation')return
 const {rules,jobs}=data
 const states={queued:'排队中',running:'进行中',interrupted:'发送状态未知',cancelled:'已取消',failed:'失败',sent:'已发消息'}
 const button=(action,text,key=0,cls='line')=>`<button type="button" class="${cls}" data-auto="${action}" data-key="${key}">${text}</button>`
 main.innerHTML=`<section class="sheet"><div id="automation">
 <div class="between"><h1>自动化</h1>${button('refresh','刷新')}</div>
 <label>作用会话<select id="auto-room">${db.rooms.map(r=>`<option value="${r.id}" ${r.id===id?'selected':''}>${label(r)}${r.archived?' · 已归档':''}</option>`).join('')}</select></label>
 <div class="panel"><h2>主动汇报</h2><p>${current.archived?'会话已归档，暂停发送。':'按规则向负责人发送消息，或用 @姓名 指定成员。每次回复都会使用模型额度。'}</p>
 ${rules.map(r=>`<article><small>${'每 '+r.seconds/60+' 分钟'+(current.archived?'':' · 下次 '+stamp(r.due))}</small><div>${esc(r.message)}</div><footer>${button('remove','删除规则',r.id)}</footer></article>`).join('')}
 ${current.archived?'':`<form><div class="row">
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
 form.onsubmit=e=>{
 e.preventDefault();e.stopPropagation()
 save({action:'rule',seconds:Number(form.elements.minutes.value)*60,message:form.elements.message.value})
 }
 }
 root.onclick=e=>{
 const target=e.target.closest('[data-auto]')
 if(!target)return
 const {auto:action,key}=target.dataset
 const payload={action,id:Number(key)}
 if(action==='refresh')return automationPage(id)
 if(action==='remove'&&!confirm('确认删除这一项？'))return
 save(payload)
 }
}

document.addEventListener('click',e=>{
 const button=e.target.closest('[data-act=quote]')
 const input=$('#text')
 if(!button||!input)return
 const t=turns.find(item=>item.answer&&item.id===Number(button.dataset.id))
 if(!t?.reply)return
 const quote='「引用 '+db.staff[t.target].name+' · 消息 #'+t.id+'」\n'+t.reply.split('\n').map(line=>'> '+line).join('\n')+'\n'
 const text=input.value+(input.value?'\n':'')+quote
 if(text.length>input.maxLength)return notify('引用内容超过消息长度上限')
 insert(text)
 input.setSelectionRange(text.length,text.length)
})
