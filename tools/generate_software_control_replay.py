from pathlib import Path
import json
R=Path(__file__).resolve().parent.parent
E=json.loads((R/'reports/software-controls-replay-original-rea.json').read_text())
d=json.loads(''.join(f['data'] for f in E['normalized_result']['frames']).replace('\r',''))
(R/'reports/software-controls-replay-original.json').write_text(json.dumps(d,indent=2)+'\n')
def arr(h):return '&['+','.join('0x'+h[i:i+2] for i in range(0,len(h),2))+']'
rows=[]
for row in d['records']:
 rows.append('    ('+json.dumps(row['label'])+','+row['request']+','+arr(row['input_top'])+','+arr(row['input_payload'] or '')+','+arr(row['response'])+','+arr(row.get('payload',''))+'),')
out=R/'src/nvidia/tests/fixtures/software_controls.rs';out.write_text('// Original REA Evidence '+E['evidence_id']+'\n[\n'+'\n'.join(rows)+'\n]\n')
print('Generated',len(rows),'original control records')
