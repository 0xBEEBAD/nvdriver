#!/usr/bin/env python3
from pathlib import Path
import json,argparse
p=argparse.ArgumentParser();p.add_argument('--check',action='store_true');a=p.parse_args();R=Path(__file__).resolve().parents[1];data=json.loads((R/'reports/timer-alarm-original.json').read_text());tags={'flag':0,'access':1,'write':2,'time':3,'pending':4,'diagnostic':5};s='use super::Vector;\n// Actual original016384/059642/059655 instruction outputs; not Rust-generated expectations.\n#[rustfmt::skip]\npub(super) const VECTORS: &[Vector] = &[\n'
for row in data['cases']:
 c=row['input'];events=','.join('&['+','.join(map(str,[tags[e[0]],*e[1:]]))+']'for e in row['events']);values=','.join(map(str,c['times']));pending=','.join(map(str,c['pending']));status='None'if row['status']is None else'Some('+str(row['status'])+')';s+='Vector {kind:%d,deadline:%d,flags:%d,gpu908:%d,disabled:%d,countdown:%d,policy:%d,times:&[%s],pending:&[%s],events:&[%s],status:%s},\n'%({'alarm':0,'schedule':1,'countdown':2}[c['kind']],c['deadline'],c['flags'],c['gpu908'],c['disabled'],c['countdown'],{'valid':0,'not_loaded':1,'inaccessible':2}[c['policy']],values,pending,events,status)
s+='];\n';dest=R/'tests/timer-alarm/vectors.rs'
if a.check:assert dest.read_text()==s,'Original alarm Rust vectors drift'
else:dest.write_text(s)
print(len(data['cases']),'independent original vectors retained')
