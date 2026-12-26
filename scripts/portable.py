from pathlib import Path
import shutil,json,zipfile,hashlib
def digest(stream):
    h = hashlib.sha256()
    for chunk in iter(lambda:stream.read(1024*1024),b''):
        h.update(chunk)
    return h.hexdigest()
version=json.loads(Path('package.json').read_text(encoding="utf-8-sig"))["version"]
root=Path('release/noctlume-x64')
files=list(map(Path,['noctlume.exe','node.exe','service.cjs','dpapi.node','THIRD-PARTY-NOTICES.txt']))
payloadRoot=Path('.')
files.extend(payloadRoot/f for f in ['infer.cjs','noctlume-output.exe'])
models=['Node-LICENSE.txt','AutoEq-LICENSE.txt','Demucs-LICENSE.txt','Apache-2.txt','ORT-NOTICES.txt','encoder_model_quantized.onnx','decoder_model_quantized.onnx','htdemucs.onnx','tokenizer_config.json','tokenizer.json']
files.extend(payloadRoot/'models'/f for f in models)
for module in ['onnxruntime-node','onnxruntime-common']:
    source=Path('node_modules',module)
    files.append(payloadRoot/source/'package.json')
    files.extend(payloadRoot/p for p in (source/'dist').rglob("*") if p.is_file() and (p.suffix=='.js' or p.name=='package.json'))
files.extend(payloadRoot/p for p in Path("node_modules/onnxruntime-node/bin/napi-v6/win32/x64").iterdir() if p.suffix in ('.dll','.node'))
# App-local Microsoft VC143 runtime for the native ONNX module.
runtime=Path(".cache/crt.vsix")
url="https://download.visualstudio.microsoft.com/download/pr/45d3b8dd-bced-4b37-9974-142f748d710c/4aaf54db0bfc9435f7c3660e1a00237a4b556042bfeea64bde44c2e0194e6ee5/Microsoft.VC.14.44.17.14.CRT.Redist.X64.base.vsix"
if not runtime.exists():
    import urllib.request
    with urllib.request.urlopen(url,timeout=60) as response:
        payload=response.read(4_000_000)
    if hashlib.sha256(payload).hexdigest()!=url.split('/')[-2]:
        raise ValueError("Invalid runtime download")
    runtime.write_bytes(payload)
if hashlib.sha256(runtime.read_bytes()).hexdigest()!=url.split('/')[-2]:
    raise ValueError("Runtime integrity check failed")
libraries={}
with zipfile.ZipFile(runtime) as v:
    for dll in ["vcruntime140.dll","vcruntime140_1.dll","msvcp140.dll","msvcp140_1.dll"]:
        source="Contents/VC/Redist/MSVC/14.44.35112/x64/Microsoft.VC143.CRT/"+dll
        libraries[dll]=v.read(source)
cab=Path('.cache/v05/webview.cab')
if not cab.exists():
    import urllib.request
    cab.parent.mkdir(exist_ok=True,parents=True)
    urllib.request.urlretrieve('https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/bedba21e-005c-4139-81c2-3d01146d4940/Microsoft.WebView2.FixedVersionRuntime.159.0.4402.78.x64.cab',cab)
with cab.open('rb') as data:
    if digest(data)!='d54077f554cd2c9091184320396a4264dc21507c21c5985b487287ab9840682a':
        raise ValueError('WebView2 integrity check failed')
target=root.parent/f'noctlume-{version}-Portable.exe'
temp=Path('.cache')/'noctlume-portable.tmp'
shutil.copyfile('.cache/launcher.exe',temp)
with zipfile.ZipFile(temp,'a',compression=zipfile.ZIP_DEFLATED,compresslevel=5) as z:
    for f in files:
        p=root/f
        assert p.resolve().is_relative_to(root.resolve()) and not {'.qa','data','profile','Local Storage'}.intersection(f.parts)
        assert not f.name.endswith(('.bin.new','session.bin','files.json','.sqlite3','library-import.tmp','versions.json','.log','.map'))
        z.write(p,f.as_posix())
    for dll,content in libraries.items():
        z.writestr(dll,content)
    z.write(cab,'webview.cab',compress_type=zipfile.ZIP_STORED)
with zipfile.ZipFile(temp) as z:
    assert z.testzip() is None
    assert len(set(z.namelist()))==len(files)+len(libraries)+1
    for name in ['noctlume.exe','service.cjs','infer.cjs','noctlume-output.exe']:
        assert z.read(name)==(root/name).read_bytes()
    print('CRC and whitelist OK',len(z.namelist()))
temp.replace(target)
with target.open('rb') as exe:
    print(target,target.stat().st_size,digest(exe))
