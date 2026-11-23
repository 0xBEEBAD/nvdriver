#!/usr/bin/env python3
"""Pack immutable original trace buffers for a recorded-only backend test."""
from pathlib import Path
import json,struct,hashlib
root=Path(__file__).resolve().parents[1];source=Path('/home/geodd/nvidia-driver/analysis-580.178.04/reports/cuda-compute-exact-allocation-ioctl-payloads.jsonl');rows=[json.loads(x)for x in source.read_text().splitlines()];out=bytearray();known=0
for row in rows:
 req=int(row['request'],16);a=bytes.fromhex(row['before']);b=bytes.fromhex(row['after']);p=bytes.fromhex(row['params_before']);q=bytes.fromhex(row['params_after']);assert len(a)==len(b) and len(p)==len(q)
 out+=struct.pack('<III',req,len(a),len(p))+a+b+p+q
 known+=req in [0xc020462a,0xc030462b,0xc0104629]
(root/'src/nvidia/tests/fixtures/transport-trace.bin').write_bytes(out);(root/'reports/transport-trace-provenance.json').write_text(json.dumps({'source':str(source),'source_sha256':hashlib.sha256(source.read_bytes()).hexdigest(),'fixture_sha256':hashlib.sha256(out).hexdigest(),'total_records':len(rows),'implemented_transport_records':known,'other_request_records':len(rows)-known,'scope':'Test-only recorded backend injects historical outputs; this is not new driver execution or live conformance.'},indent=2)+'\n');print(len(rows),'records',known,'implemented transports',len(out),'bytes')
