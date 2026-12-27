#!/usr/bin/env python3
"""Local Studio M1/M4 comparison: pinned models, shared image and scale, no downloads."""
import argparse
import datetime
import hashlib
import json
import os
import pathlib
import platform
import queue
import struct
import subprocess
import threading
import time
import uuid

SPECS = {
    'pulse-m': ('4xLocalSRPhoto_PULSE-96x12.safetensors', '5446207377284658a3c306dd5eac0aa2662f4f9344ee10f59ea3ab4ec67c18c1', 8142848, 32),
    'pulse-s': ('4xLocalSRPhoto_PULSE-64x8.safetensors', '73e4b540753cbe8ba2897cef2c6c3e8e51436835fa6c67217a997c3e1b13ea17', 2479984, 32),
    'fast': ('WinkyUpscaler2-Fast_x4.safetensors', '880dd0468dc697d01b96ba21b0956f4e19c5cf4b700640b698bdfc35bb89689f', 6472940, 64),
    'detailed': ('WinkyUpscaler2-Detailed_x4.safetensors', 'fca51d75519d6b6650bdc26cc549805d29e6c6a1a63ad9909a53a052c814b231', 40866972, 192),
    'hat-l': ('HAT-L_SRx4_ImageNet-pretrain.pth', '5992bd38522f2b8faf11ea4bd8ee08de92465bb66892166576999afc36d60043', 165774123, 16),
}
LIGHT_MODELS = ('pulse-m', 'pulse-s', 'fast', 'detailed')


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def default_fixture():
    here = pathlib.Path(__file__).resolve().parent
    return next((p for p in (here / 'Тест обработки/До.jpg', here.parent / 'tests/fixtures/faces/two_faces_colour.jpg') if p.is_file()), here / 'Тест обработки/До.jpg')


def run_model(args, name, model, fixture, root, machine):
    filename, sha, _, halo = SPECS[name]
    folder = root / name
    folder.mkdir()
    output = folder / 'result.png'
    expected = (900 * args.scale, 867 * args.scale)
    auto = name in ('pulse-s', 'pulse-m') and not args.fixed_mps
    env = os.environ.copy()
    env.update(LOCALSR_MODEL_DIR=str(args.models), LOCALSR_WORK_DIR=str(folder), LOCALSR_COREML_CACHE=str(folder / 'coreml'), LOCALSR_ONNX_GATE_CACHE=str(folder / 'onnx'), LOCALSR_SPEED_TABLE=str(folder / 'speed.json'), LOCALSR_PROBE_CACHE=str(folder / 'probe.json'), LOCALSR_BENCHMARK_CACHE=str(folder / 'benchmark.json'))
    events = queue.Queue()
    started = time.monotonic()
    peak = []
    stop = threading.Event()
    with (folder / 'stderr.log').open('w') as err, (folder / 'events.jsonl').open('w') as raw:
        worker = subprocess.Popen([str(args.app / 'Contents/Resources/engine/localsr-worker')], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err, text=True, env=env, bufsize=1)

        def reader():
            for line in worker.stdout:
                events.put(line)
            events.put(None)

        def sample_rss():
            while not stop.is_set():
                try:
                    r = subprocess.check_output(['/bin/ps', '-o', 'rss=', '-p', str(worker.pid)], text=True, stderr=subprocess.DEVNULL).strip()
                    if r:
                        peak.append(int(r))
                except (ValueError, subprocess.CalledProcessError):
                    pass
                stop.wait(0.35)

        threading.Thread(target=reader, daemon=True).start()
        rss_thread = threading.Thread(target=sample_rss, daemon=True)
        rss_thread.start()
        def send(kind, data):
            worker.stdin.write(json.dumps({'type': kind, 'data': data})+'\n')
            worker.stdin.flush()
        try:
            send('handshake_request', {'client_name': 'Studio M1/M4 benchmark', 'client_version': '0.8.0-beta', 'protocol_version': 1})
            deadline = time.monotonic() + (600 if name == 'hat-l' else 240)
            sent = False
            done = None
            while time.monotonic() < deadline:
                try:
                    line = events.get(timeout=1)
                except queue.Empty:
                    continue
                if line is None:
                    raise RuntimeError('Движок завершился до окончания обработки.')
                raw.write(line)
                raw.flush()
                try:
                    msg = json.loads(line)
                except ValueError:
                    continue
                kind = msg.get('type')
                if kind == 'engine_info' and not sent:
                    print(f'{name}: обработка {args.scale}×…', flush=True)
                    send('job_request', dict(job_id=str(uuid.uuid4()), image_path=str(fixture), model_path=str(model), output_path=str(output), output_format='png', device='mps', tile_size=256, halo=halo, precision='auto' if auto else 'fp32', jpeg_quality=98, preserve_metadata=True, safe_memory=True, output_scale=args.scale, neural_engine=auto, automatic_device=auto, preview_enabled=False, output_bit_depth=8))
                    sent = True
                if kind in ('job_completed', 'job_failed', 'job_cancelled'):
                    done = msg
                    break
            if not done or done['type'] != 'job_completed':
                raise RuntimeError('Не удалось закончить тест; подробности в events.jsonl и stderr.log.')
            total = time.monotonic() - started
            with output.open('rb') as f:
                header = f.read(24)
            if header[:8] != b'\x89PNG\r\n\x1a\n' or struct.unpack('>II', header[16:24]) != expected:
                raise RuntimeError('Неожиданный формат или размер результата.')
            data = done['data']
            result = dict(machine, model=name, filename=filename, model_sha256=sha, passed=True, scale=args.scale, output=f'{expected[0]}×{expected[1]}', job_seconds=round(data['elapsed_seconds'], 3), inference_seconds=round(data['inference_seconds'], 3), total_seconds=round(total, 3), peak_worker_rss_mib=round(max(peak)/1024, 1) if peak else None, tile_size=256, halo=halo, device_policy='automatic/MPS/ANE' if auto else 'MPS FP32', notes=data.get('notes', ''), output_sha256=digest(output))
            (folder/'REPORT.json').write_text(json.dumps(result, indent=2, ensure_ascii=False)+'\n')
            print(f"{name}: {result['job_seconds']} с обработка; {result['inference_seconds']} с инференс; {result['total_seconds']} с с запуском.", flush=True)
            return result
        finally:
            stop.set()
            rss_thread.join(timeout=2)
            try:
                send('shutdown_request', {})
            except (BrokenPipeError, OSError):
                pass
            try:
                worker.wait(timeout=10)
            except subprocess.TimeoutExpired:
                worker.terminate()
                worker.wait(timeout=10)


def main():
    ap = argparse.ArgumentParser(description='Сравнение моделей на одинаковом снимке M1/M4; ничего не скачивает.')
    ap.add_argument('--model', choices=('all', *SPECS), default='all')
    ap.add_argument('--scale', type=int, choices=(2, 4), default=2)
    ap.add_argument('--fixed-mps', action='store_true', help='Одинаковый MPS FP32 для всех моделей вместо рекомендуемого автоускорения PULSE.')
    ap.add_argument('--app', type=pathlib.Path, default=pathlib.Path('/Applications/LocalSR Studio.app'))
    ap.add_argument('--models', type=pathlib.Path, default=pathlib.Path.home()/'Library/Application Support/LocalSR Studio/models')
    ap.add_argument('--fixture', type=pathlib.Path, default=default_fixture())
    args = ap.parse_args()
    if platform.machine() != 'arm64' or int(platform.mac_ver()[0].split('.')[0]) < 14:
        raise SystemExit('Нужен Mac с Apple Silicon и macOS 14 или новее.')
    if not (args.app/'Contents/Resources/engine/localsr-worker').is_file() or not args.fixture.is_file():
        raise SystemExit('Установите Studio из комплекта и не удаляйте тестовую фотографию.')
    subprocess.run(['/usr/bin/codesign', '--verify', '--strict', str(args.app)], check=True)
    root = pathlib.Path.home()/'Desktop'/('LocalSR-Benchmark-suite-'+datetime.datetime.now().strftime('%Y%m%d-%H%M%S')+'-'+uuid.uuid4().hex[:6]); root.mkdir()
    machine = dict(chip=subprocess.check_output(['/usr/sbin/sysctl','-n','machdep.cpu.brand_string'],text=True).strip(), memory_gib=int(subprocess.check_output(['/usr/sbin/sysctl','-n','hw.memsize'],text=True))//2**30, macos=platform.mac_ver()[0], architecture=platform.machine(), input='900×867', fixture_sha256=digest(args.fixture), scale=args.scale)
    print(f"{machine['chip']}, {machine['memory_gib']} ГиБ, тест {args.scale}×. Закройте тяжёлые приложения для сравнения.", flush=True)
    results = []
    for name in LIGHT_MODELS if args.model == 'all' else (args.model,):
        filename, sha, size, _ = SPECS[name]
        if name == 'hat-l':
            print('HAT-L: медленная модель максимальной точности, может занять несколько минут.', flush=True)
        model = next((p for p in args.models.rglob(filename) if p.is_file() and not p.is_symlink() and p.stat().st_size == size and digest(p) == sha), None)
        if not model:
            results.append(dict(model=name, passed=False, reason='missing_or_different_model'))
            print(f'{name}: отсутствует проверенная модель. Загрузите через «Модели»; пропускаю.', flush=True)
            continue
        try:
            results.append(run_model(args, name, model, args.fixture, root, machine))
        except Exception as error:
            results.append(dict(model=name, passed=False, reason=str(error)))
            print(f'{name}: {error}', flush=True)
        finally:
            (root/'SUMMARY.json').write_text(json.dumps(dict(machine=machine, results=results, rss_note='RSS is a sampled worker-process value, not peak total unified/GPU memory.'), indent=2, ensure_ascii=False)+'\n')
    (root/'SUMMARY.json').write_text(json.dumps(dict(machine=machine, results=results, rss_note='RSS is a sampled worker-process value, not peak total unified/GPU memory.'), indent=2, ensure_ascii=False)+'\n')
    print(f'\nСводный отчёт: {root / "SUMMARY.json"}', flush=True)
    return 0 if all(r.get('passed') for r in results) else 1

if __name__ == '__main__':
    raise SystemExit(main())
