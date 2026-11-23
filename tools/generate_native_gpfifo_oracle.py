#!/usr/bin/env python3
"""Compile actual shipped580 inherited Volta kernel GPFIFO setter in an isolated C harness."""
from pathlib import Path
import argparse,hashlib,json,re,subprocess,tempfile
R=Path(__file__).resolve().parents[1];p=argparse.ArgumentParser();p.add_argument('--check',action='store_true');args=p.parse_args()
S=Path('/home/geodd/nvidia-driver/analysis-580.178.04/extracted/kernel');U=S/'nvidia-uvm';source=(U/'uvm_hal.c').read_text();table=source[source.index('static uvm_hal_class_ops_t host_table[]'):];table=table[:table.index('\n};')]
entries={}
starts=list(re.finditer(r'\.id\s*=\s*([A-Z0-9_]+)\s*,',table))
for i,m in enumerate(starts):
 body=table[m.end():starts[i+1].start() if i+1<len(starts)else len(table)];parent=re.search(r'\.parent_id\s*=\s*([A-Z0-9_]+)',body);setter=re.search(r'\.set_gpfifo_entry\s*=\s*([a-z0-9_]+)',body);entries[m[1]]=(parent[1]if parent else None,setter[1]if setter else None)
chain=[];name='VOLTA_CHANNEL_GPFIFO_A'
while True:
 chain.append(name);parent,setter=entries[name]
 if setter:break
 assert parent;name=parent
assert setter=='uvm_hal_maxwell_host_set_gpfifo_entry';assert entries['TURING_CHANNEL_GPFIFO_A'][1]=='uvm_hal_turing_host_set_gpfifo_entry'
text=(U/'uvm_maxwell_host.c').read_text();a=text.index('void '+setter+'(');b=text.index('{',a);depth=1;i=b+1
while depth:
 depth+=(text[i]=='{')-(text[i]=='}');i+=1
function=text[a:i]
macros=(U/'uvm_push_macros.h').read_text();a=macros.index('#define HWCONST(d,');b=macros.index('\n\n',a);macro_text=macros[a:b]
assert 'PRIV,   KERNEL' in function
c='''#include <stdio.h>
#include <stdbool.h>
#include <assert.h>
#include "nvtypes.h"
#include "nvmisc.h"
#include "cla16f.h"
#include "clc36f.h"
#define UVM_ASSERT(x) assert(x)
#define UVM_ASSERT_MSG(x,...) assert(x)
#define HWMASK(d,r,f) DRF_MASK(NV ## d ## _ ## r ## _ ## f)
typedef enum {UVM_GPFIFO_SYNC_PROCEED=0,UVM_GPFIFO_SYNC_WAIT=1} uvm_gpfifo_sync_t;
static bool uvm_global_is_suspended(void){return false;}
_Static_assert(DRF_DEF(C36F,_GP_ENTRY1,_PRIV,_KERNEL)==(1u<<8),"Volta PRIV_KERNEL bit");
'''+macro_text+'\n'+function+'''
int main(void){NvU64 addresses[]={0,4,0x105000,0x1234567800ULL,0xffff000000ULL};NvU32 lengths[]={4,8,48,4096,65536};
for(unsigned a=0;a<5;a++)for(unsigned n=0;n<5;n++)for(unsigned w=0;w<2;w++){
NvU64 result;uvm_hal_maxwell_host_set_gpfifo_entry(&result,addresses[a],lengths[n],w?UVM_GPFIFO_SYNC_WAIT:UVM_GPFIFO_SYNC_PROCEED);
NvU32 lo=DRF_NUM(C36F,_GP_ENTRY0,_GET,NvU64_LO32(addresses[a])>>2);NvU32 hi=DRF_NUM(C36F,_GP_ENTRY1,_GET_HI,NvU64_HI32(addresses[a]))|DRF_NUM(C36F,_GP_ENTRY1,_LENGTH,lengths[n]>>2)|DRF_DEF(C36F,_GP_ENTRY1,_PRIV,_KERNEL)|DRF_NUM(C36F,_GP_ENTRY1,_SYNC,w);
assert(result==(lo|((NvU64)hi<<32)));printf("(%llu,%u,%s,%llu),\\n",(unsigned long long)addresses[a],lengths[n],w?"true":"false",(unsigned long long)result);
}return 0;}
'''
with tempfile.TemporaryDirectory() as tmp:
 path=Path(tmp);(path/'oracle.c').write_text(c);subprocess.run(['cc','-std=gnu11','-Wall','-Wextra','-Werror','-I'+str(S/'common/inc'),'-I'+str(U),str(path/'oracle.c'),'-o',str(path/'oracle')],check=True);rows=subprocess.check_output([str(path/'oracle')],text=True)
generated='// Actual shipped580 Volta inherited kernel setter and C36F class macros.\nconst CASES: &[(u64,u32,bool,u64)] = &[\n'+rows+'];\n';out=R/'tests/oracles/native-gpfifo-vectors.rs'
if args.check:
 if not out.is_file()or out.read_text()!=generated:raise SystemExit('Native Volta GPFIFO vectors differ')
else:out.write_text(generated)
files=[U/n for n in ['uvm_hal.c','uvm_maxwell_host.c','uvm_push_macros.h','clc36f.h','cla16f.h','uvm_channel.c']]
(R/'reports/native-gpfifo-privilege-proof.json').write_text(json.dumps(dict(passed=True,inheritance=chain,resolved_setter=setter,turing_override=entries['TURING_CHANNEL_GPFIFO_A'][1],kernel_privilege_bit=8,cases=50,files={str(f):hashlib.sha256(f.read_bytes()).hexdigest()for f in files},scope='Actual shipped580 C setter body compiled unchanged with lifecycle/assert adapters and its HWVALUE/HWCONST macros; C36F class independently checks resulting word. Exact ordinary kernel-owned privileged UVM/acceptance-channel policy, not user CUDA channels or GPU execution.',ramfc_requirement='Configure actual kernel channel privilege (selected027974 sets RAMFC HCE_CTRL0xe4 bit5).',rust_format='HostFormat::MaxwellKernel'),indent=2)+'\n');print('50 actual shipped580 inherited Volta GPFIFO setter/class cases passed')
