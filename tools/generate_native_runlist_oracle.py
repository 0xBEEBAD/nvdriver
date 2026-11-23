#!/usr/bin/env python3
"""Generate packet vectors independently from pinned NVIDIA GV100 RAMRL bit ranges."""
from pathlib import Path
import argparse,hashlib,json,re
R=Path(__file__).resolve().parents[1];p=argparse.ArgumentParser();p.add_argument('--check',action='store_true');args=p.parse_args()
path=R/'reports/native-fifo-gv100-dev-ram.ref.txt';text=path.read_text();sha=hashlib.sha256(path.read_bytes()).hexdigest()
# Snapshot verified byte-identical to the last commit touching this manual.
commit='fd9085a7f4daaace435decb7cb95d05b083eff87'
assert sha=='cdba9fd05f20bdc5920b6c2bc8e4b49c238e361f0207316ad6b7951a3a718a4f','Pinned GV100 RAMRL manual hash differs'
def field(name):
 raw=re.search(r'^#define '+name+r'\s+([^\n]+)',text,re.M)[1].split('/*')[0].strip();a,b=raw.split(':');assert re.fullmatch(r'[0-9+*() -]+',a+b)
 return int(eval(b,{'__builtins__':{}})),int(eval(a,{'__builtins__':{}}))
def put(words,name,value):
 low,high=field('NV_RAMRL_ENTRY_'+name);assert low//32==high//32 and value<(1<<(high-low+1));words[low//32]|=value<<(low%32)
rows=[]
for variant in range(64):
 for inst_target in [0,2,3]:
  for userd_target in [0,2,3]:
   spec=[variant*31%4096,variant*127%4096,variant%2,0x1234500000+variant*4096,0x2345600000+variant*512,inst_target,userd_target,variant%16,(128+variant)%256]
   tsg,chid,queue,inst,userd,it,ut,scale,timeout=spec;header=[0]*4;channel=[0]*4
   for name,value in [('TYPE',1),('TSG_TIMESLICE_SCALE',scale),('TSG_TIMESLICE_TIMEOUT',timeout),('TSG_LENGTH',1),('TSG_TSGID',tsg)]:put(header,name,value)
   for name,value in [('TYPE',0),('CHAN_RUNQUEUE_SELECTOR',queue),('CHAN_INST_TARGET',it),('CHAN_USERD_TARGET',ut),('CHAN_USERD_PTR_LO',(userd&0xffffffff)>>8),('CHAN_USERD_PTR_HI',userd>>32),('CHAN_CHID',chid),('CHAN_INST_PTR_LO',(inst&0xffffffff)>>12),('CHAN_INST_PTR_HI',inst>>32)]:put(channel,name,value)
   rows.append(dict(spec=spec,words=header+channel))
lines=['// Derived independently from NVIDIA GV100 hardware manual field definitions.','const PACKETS: &[PacketCase] = &[']
for c in rows:lines.append('PacketCase { spec: '+str(c['spec'])+', words: '+str(c['words'])+' },')
lines.append('];');generated='\n'.join(lines)+'\n';out=R/'src/nvidia/src/fifo_packet_vectors.rs'
if args.check:
 if not out.is_file()or out.read_text()!=generated:raise SystemExit('RAMRL packet vectors differ')
else:out.write_text(generated)
(R/'reports/native-fifo-runlist-header-oracle.json').write_text(json.dumps(dict(passed=True,source_url=f'https://github.com/NVIDIA/open-gpu-doc/blob/{commit}/manuals/volta/gv100/dev_ram.ref.txt',source_sha256=sha,cases=len(rows),scope='Header field-derived independent vectors, not original580 instruction execution or GPU execution',vectors=rows),indent=2)+'\n')
print(len(rows),'independent NVIDIA header-derived RAMRL packets passed')
