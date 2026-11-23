#!/usr/bin/env python3
"""Original inferred-C 020155 lifecycle oracle with replacement callbacks, no GPU IO."""
from pathlib import Path
import argparse,subprocess,json,hashlib
r=Path(__file__).resolve().parent.parent;p=argparse.ArgumentParser();p.add_argument('--check',action='store_true');a=p.parse_args()
c=r/'tools/gpu_clock_factory_oracle.c';binary=r/'target/clock-factory-oracle';binary.parent.mkdir(exist_ok=True)
subprocess.run(['cc','-std=gnu11','-O0','-fno-strict-aliasing',str(c),'-o',str(binary)],check=True)
n,h=subprocess.check_output([str(binary)],text=True).strip().split()
code=f'// Generated from literal original inferred C 020155 lifecycle.\nconst ORIGINAL_CASES: usize = {n};\nconst ORIGINAL_HASH: u64 = 0x{h};\n'
report={'source_sha256':'5269a23ffba19a17fe16f076463e7ad4151254659441d1711bee6c6221ff6f4b','oracle_c_sha256':hashlib.sha256(c.read_bytes()).hexdigest(),'cases':int(n),'fnv1a64':h,'domain':'2existing-pool x3actual-parent x2executed-registry-status x128policy/protected masks; actual021074/109/101reset and literal020198mapping','limits':'Literal original inferred020155/020198/021074/021109/021101 C. Level factory is a fixture, not original020153; node callbacks are recorders. No original machine code or hardware runs.'}
for out,text in [(r/'src/nvidia/src/gpu/clock_factory_oracle.rs',code),(r/'reports/gpu-clock-factory-oracle.json',json.dumps(report,indent=2)+'\n')]:
 if a.check:
  if out.read_text()!=text:raise SystemExit('Stale '+str(out))
 else:out.write_text(text)
print(f'Original clock-020155 lifecycle oracle:{n} cases;{h}')
