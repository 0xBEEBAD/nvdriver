#!/usr/bin/env python3
"""Bounded NULL-control transport probe. No GPU objects/commands are requested."""
import os,fcntl,struct,json,pathlib,errno
records=[];fd=os.open('/dev/nvidiactl',os.O_RDWR)
try:
 for command in [0,0x20800000,0x4000]:
  for pointer,size,flags in [(0,0,0),(0,4,0),(0xffffffffffffffff,4,0),(0xffffffffffffffff,4,1)]:
   b=bytearray(struct.pack('<IIIIQII',0xdeadbeef,0xdeadbeef,command,flags,pointer,size,0xa5a5a5a5));rc=0
   try:fcntl.ioctl(fd,0xc020462a,b,True)
   except OSError as e:rc=e.errno
   records.append(dict(command=hex(command),pointer=hex(pointer),size=size,flags=flags,linux_errno=rc,NV_status=struct.unpack_from('<I',b,28)[0],response=b.hex()))
finally:os.close(fd)
print(json.dumps(dict(scope='NULL controls only; no resource allocations or GPU commands',version=pathlib.Path('/sys/module/nvidia/version').read_text().strip(),records=records),indent=2))
