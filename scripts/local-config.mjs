import {readFileSync as read,writeFileSync as write,existsSync,mkdirSync} from 'node:fs'
import {randomBytes} from 'node:crypto'
import {homedir} from 'node:os'

const dir=homedir()+'/.config/agent-team/services'
process.umask(0o077)
mkdirSync(dir,{recursive:true})
const token=()=>randomBytes(30).toString('hex')
const local=dir+'/client.env'
if(!existsSync(local))write(local,`TEAM_S3_ACCESS=team${token().slice(0,10)}\nTEAM_S3_SECRET=${token()}\n`)
const env=Object.fromEntries(read(local,'utf8').trim().split('\n').map(s=>s.split('=')))
const {TEAM_S3_ACCESS:accessKey,TEAM_S3_SECRET:secretKey}=env
write(dir+'/s3.json',JSON.stringify({identities:[{name:'team',credentials:[{accessKey,secretKey}],actions:['Admin','Read','Write','List','Tagging']}]}))
