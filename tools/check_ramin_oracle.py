#!/usr/bin/env python3
"""Compile exact GP100/GV100 PDB HAL functions against their published RAMIN headers."""
import hashlib,json,subprocess,tempfile
from pathlib import Path
R=Path(__file__).resolve().parents[1];S=Path('/home/geodd/nvidia-driver/analysis-580.178.04/reference/open-gpu-kernel-modules-580.178.04/src')
GP=S/'nvidia/src/kernel/gpu/mmu/arch/pascal/kern_gmmu_gp100.c';GV=S/'nvidia/src/kernel/gpu/mmu/arch/volta/kern_gmmu_gv100.c';HP=S/'common/inc/swref/published/pascal/gp100/dev_ram.h';HV=S/'common/inc/swref/published/volta/gv100/dev_ram.h'
def function(path,name):
 text=path.read_text();start=text.rfind('NV_STATUS',0,text.index(name+'\n'));pos=text.index('{',start);level=1;end=pos+1
 while level:level+=(text[end]=='{')-(text[end]=='}');end+=1
 return text[start:end]
prefix=r'''
#include <stdint.h>
#include <stdio.h>
#include <assert.h>
#include "GPHEADER"
#include "GVHEADER"
typedef uint32_t NvU32;typedef uint64_t NvU64;typedef uint64_t RmPhysAddr;typedef int NV_STATUS;
typedef struct {int unused;} OBJGPU,KernelGmmu,KernelFifo;
typedef struct {NvU64 address;NvU32 aperture,vol;} MEMORY_DESCRIPTOR;typedef MEMORY_DESCRIPTOR *PMEMORY_DESCRIPTOR;
typedef struct {NvU32 version;} GMMU_FMT;
typedef struct {MEMORY_DESCRIPTOR*root;GMMU_FMT*fmt;NvU64 big;} OBJVASPACE;typedef OBJVASPACE OBJGVASPACE;
typedef struct {int bIsClientAdmin,bIsFaultReplayable,bIsZombieSubctx;} INST_BLK_INIT_PARAMS;
#define NV_OK 0
#define NV_ERR_INVALID_STATE 0x40
#define NV_ERR_INVALID_PARAMETER 0x1f
#define FIFO_PDB_IDX_BASE UINT32_MAX
#define GMMU_FMT_VERSION_2 2
#define FERMI_BIG_PAGESIZE_64K 65536
#define AT_GPU 0
#define NV_ASSERT(x) assert(x)
#define NV_ASSERT_OR_RETURN(x,e) do{if(!(x))return(e);}while(0)
#define NV_PRINTF(...)
#define DBG_BREAKPOINT() assert(0)
#define dynamicCast(p,t) ((t*)(p))
#define GPU_GET_KERNEL_GMMU(p) ((KernelGmmu*)(p))
#define GPU_GET_KERNEL_FIFO(p) ((KernelFifo*)(p))
#define NvU64_LO32(v) ((uint32_t)(v))
#define NvU64_HI32(v) ((uint32_t)((v)>>32))
#define FIELD(p,f) NV##p##f
#define FIELDI(p,f,i) NV##p##f(i)
#define SF_OFFSET(f) (((0?f)/32)*4)
#define MASK(f) ((UINT64_C(1)<<((1?f)-(0?f)+1))-1)
#define NUM(f,v) (((uint32_t)((v)&MASK(f)))<<((0?f)%32))
#define SF_NUM(p,f,v) NUM(FIELD(p,f),v)
#define SF_DEF(p,f,c) SF_NUM(p,f,NV##p##f##c)
#define SF_IDX_NUM(p,f,v,i) NUM(FIELDI(p,f,i),v)
#define SF_IDX_DEF(p,f,c,i) SF_IDX_NUM(p,f,NV##p##f##c,i)
static const GMMU_FMT*gvaspaceGetGmmuFmt(OBJGVASPACE*v,OBJGPU*g){(void)g;return v->fmt;}
static MEMORY_DESCRIPTOR*vaspaceGetKernelPageDirBase(OBJVASPACE*v,OBJGPU*g){(void)g;return v->root;}
static MEMORY_DESCRIPTOR*vaspaceGetPageDirBase(OBJVASPACE*v,OBJGPU*g){(void)g;return v->root;}
static NvU64 vaspaceGetBigPageSize(OBJVASPACE*v){return v->big;}
static NvU64 memdescGetPhysAddr(MEMORY_DESCRIPTOR*m,int a,int b){(void)a;(void)b;return m->address;}
static NvU32 kgmmuGetHwPteApertureFromMemdesc(KernelGmmu*g,MEMORY_DESCRIPTOR*m){(void)g;return m->aperture;}
static NvU32 memdescGetVolatility(MEMORY_DESCRIPTOR*m){return m->vol;}
static MEMORY_DESCRIPTOR*kfifoGetDummyPageMemDesc(KernelFifo*f){(void)f;return 0;}
'''.replace('GPHEADER',str(HP)).replace('GVHEADER',str(HV))
main=r'''
int main(void){NvU64 addresses[]={0,0x12345000ULL,0x12345678000ULL,0xfffffffffffff000ULL};NvU32 targets[]={UINT32_MAX,0,63};for(unsigned a=0;a<4;a++)for(unsigned ap=0;ap<4;ap++){if(ap==1)continue;for(unsigned vol=0;vol<2;vol++)for(unsigned replay=0;replay<2;replay++)for(unsigned ver=0;ver<2;ver++)for(unsigned big=0;big<2;big++)for(unsigned t=0;t<3;t++){MEMORY_DESCRIPTOR root={addresses[a],ap,vol};GMMU_FMT fmt={ver?2:1};OBJVASPACE v={&root,&fmt,big?65536:131072};OBJGPU gpu={0};KernelGmmu k={0};INST_BLK_INIT_PARAMS p={0,replay,0};NvU32 lo,lv,hi,hv;assert(kgmmuInstBlkPageDirBaseGet_GV100(&gpu,&k,&v,&p,targets[t],&lo,&lv,&hi,&hv)==0);printf("%llu %u %u %u %u %u %u %u %u %u %u\n",(unsigned long long)addresses[a],ap,vol,replay,ver,big,targets[t],lo,lv,hi,hv);}}}
'''
with tempfile.TemporaryDirectory() as t:
 p=Path(t);(p/'oracle.c').write_text(prefix+function(GP,'kgmmuInstBlkPageDirBaseGet_GP100')+function(GV,'kgmmuInstBlkPageDirBaseGet_GV100')+main);subprocess.run(['cc','-std=c11','-Wall','-Werror','-O2',str(p/'oracle.c'),'-o',str(p/'oracle')],check=True);rows=subprocess.check_output([str(p/'oracle')],text=True).splitlines()
lines=['// Original exact580 GP100 base + GV100 subcontext HAL outputs.','pub type Vector = (u64,u8,bool,bool,bool,bool,u32,u32,u32,u32,u32);','#[rustfmt::skip]','pub const VECTORS: &[Vector] = &[']
for row in rows:
 a,ap,vol,replay,ver,big,target,lo,lv,hi,hv=map(int,row.split());lines.append(f'({a},{ap},{str(bool(vol)).lower()},{str(bool(replay)).lower()},{str(bool(ver)).lower()},{str(bool(big)).lower()},{target},{lo},{lv},{hi},{hv}),')
lines.append('];');(R/'src/nvidia/src/mmu/ramin_oracle_vectors.rs').write_text('\n'.join(lines)+'\n');(R/'reports/ramin-oracle.json').write_text(json.dumps({'passed':True,'vectors':len(rows),'source_hashes':{str(p):hashlib.sha256(p.read_bytes()).hexdigest() for p in [GP,GV,HP,HV]},'executed':'Original PDB HAL functions with descriptor/property lookup mocks; no driver/GPU execution'},indent=2)+'\n');print(len(rows),'original C RAMIN vectors')
