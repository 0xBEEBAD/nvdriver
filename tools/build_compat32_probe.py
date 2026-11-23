from pathlib import Path
import argparse,subprocess
R=Path(__file__).resolve().parent.parent
p=argparse.ArgumentParser();p.add_argument('--node',required=True);p.add_argument('--out',type=Path,required=True);a=p.parse_args()
if a.node not in ['/dev/nvidiactl','/dev/nvidia-rsctl']:raise SystemExit('Explicit original or replacement control node required')
a.out.parent.mkdir(parents=True,exist_ok=True)
subprocess.run(['cc','-m32','-std=c11','-Wall','-Wextra','-Werror','-Wno-misleading-indentation','-ffreestanding','-fno-pic','-fno-pie','-nostdlib','-static','-fno-stack-protector','-Wl,-e,_start','-DCONTROL_NODE="'+a.node+'"',str(R/'tests/oracles/compat32-client.c'),'-o',str(a.out)],check=True)
print(a.out)
