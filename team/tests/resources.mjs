import {test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {runInNewContext} from 'node:vm'

const employee={config_dir:1,resources:[{id:3,mode:'use'}]}
const db={defaults:{pi:2},staff:{a:employee,b:{config_dir:1}},rooms:[],tasks:[],resources:[
 {id:1,kind:'directory',name:'Login',target:'/workspace/1'},
 {id:2,kind:'directory',name:'Default',target:'/workspace/2'},
 {id:3,kind:'skill',name:'Review',target:'/skills/review'},
 {id:4,kind:'directory',name:'Repo',target:'/workspace/4'}
]}
const catalog={}
const ui={db,document:{addEventListener(){}},esc:String,icon:String,btn:String,$:s=>s==='#catalog'?catalog:{}}
runInNewContext(readFileSync(new URL('../web/projects.js',import.meta.url),'utf8'),ui)

test('show assigned skills before optional resources, separate native config',()=>{
 const html=ui.resourcePicker('employee',employee)
 assert.doesNotMatch(html,/Login|Default/)
 assert.match(html,/员工附加资源.*已分配 <span data-count>1</)
 assert.match(html,/data-resource="3"[^]*?value="use" selected/)
 assert.ok(html.indexOf('Review')<html.indexOf('Repo'))
})
test('retain an explicit grant even if the directory also provides native config',()=>{
 const html=ui.resourcePicker('group',{resources:[{id:1,mode:'readonly'}]})
 assert.match(html,/data-resource="1"[^]*?value="readonly" selected/)
})
test('catalog counts config references and shows the correct mount',()=>{
 ui.drawCatalog()
 assert.match(catalog.innerHTML,/Login[^]*?\/harness-config[^]*?2 位员工/)
})
