const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawn } = require('child_process');

const ROOT_DIR = path.join(__dirname, '..');
const RAPID_DIR = path.join(ROOT_DIR, 'bin', 'rapidocr');
const RAPID_EXE = path.join(RAPID_DIR, 'RapidOCR-json.exe');
const RAPID_MODELS = path.join(RAPID_DIR, 'models');
const WARMUP_DATA_DIR = process.env.POPTRANS_DATA_DIR || process.env.WINBOB_DATA_DIR;
const WARMUP_TMP_DIR = WARMUP_DATA_DIR
  ? path.join(WARMUP_DATA_DIR, 'tmp')
  : path.join(ROOT_DIR, 'data', 'tmp');
const WARMUP_BMP = path.join(WARMUP_TMP_DIR, '_ocr_keepwarm.bmp');

let proc = null;
let ready = false;
let readyWaiters = [];
let pending = null;
let queue = [];
let stdoutBuf = '';
let stopping = false;
let keepWarmTimer = null;
let lastRealOcrAt = 0;

// Generate a tiny 64x28 24bpp BMP containing crisp "Hi" so keep-warm touches BOTH det & rec ONNX models (~25ms)
function ensureWarmupBmp() {
  try {
    if (fs.existsSync(WARMUP_BMP) && fs.statSync(WARMUP_BMP).size > 5000) return WARMUP_BMP;
    fs.mkdirSync(WARMUP_TMP_DIR, { recursive: true });
    const w = 64, h = 28;
    const rowBytes = (w * 3 + 3) & ~3;
    const pixelBytes = rowBytes * h;
    const fileSize = 54 + pixelBytes;
    const buf = Buffer.alloc(fileSize, 255); // white background
    buf.write('BM', 0);
    buf.writeUInt32LE(fileSize, 2);
    buf.writeUInt32LE(54, 10);
    buf.writeUInt32LE(40, 14);
    buf.writeInt32LE(w, 18);
    buf.writeInt32LE(h, 22);
    buf.writeUInt16LE(1, 26);
    buf.writeUInt16LE(24, 28);
    buf.writeUInt32LE(pixelBytes, 34);
    const setPx = (x, y) => {
      if (x < 0 || x >= w || y < 0 || y >= h) return;
      const off = 54 + (h - 1 - y) * rowBytes + x * 3;
      buf[off] = 20; buf[off + 1] = 20; buf[off + 2] = 20;
    };
    const fillRect = (x0, y0, rw, rh) => {
      for (let yy = y0; yy < y0 + rh; yy++) {
        for (let xx = x0; xx < x0 + rw; xx++) setPx(xx, yy);
      }
    };
    // Crisp block "H" and "i"
    fillRect(14, 6, 3, 16);
    fillRect(25, 6, 3, 16);
    fillRect(17, 13, 8, 3);
    fillRect(36, 6, 3, 3);
    fillRect(36, 11, 3, 11);
    fs.writeFileSync(WARMUP_BMP, buf);
    return WARMUP_BMP;
  } catch {
    return '';
  }
}

function runSilentKeepWarm() {
  if (!proc || !ready || pending || queue.length > 0 || stopping) return;
  const bmpPath = ensureWarmupBmp();
  if (!bmpPath) return;
  queue.push({
    payload: { image_path: bmpPath },
    timeoutMs: 6000,
    resolve: () => {},
    reject: () => {},
    timer: null,
    isKeepWarm: true
  });
  flushQueue();
}

function startKeepWarmLoop() {
  stopKeepWarmLoop();
  // Touch det + rec ONNX weights every 150s when idle so Windows never pages out the ~200MB model weights
  keepWarmTimer = setInterval(() => {
    if (Date.now() - lastRealOcrAt < 90000) return;
    runSilentKeepWarm();
  }, 150000);
  if (keepWarmTimer.unref) keepWarmTimer.unref();
}

function stopKeepWarmLoop() {
  if (keepWarmTimer) {
    clearInterval(keepWarmTimer);
    keepWarmTimer = null;
  }
}

function isAvailable() {
  return (
    fs.existsSync(RAPID_EXE) &&
    fs.existsSync(path.join(RAPID_MODELS, 'ch_PP-OCRv4_det_infer.onnx')) &&
    fs.existsSync(path.join(RAPID_MODELS, 'rec_ch_PP-OCRv4_infer.onnx')) &&
    fs.existsSync(path.join(RAPID_MODELS, 'dict_chinese.txt'))
  );
}

function isCjkChar(ch) {
  return /[\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\uff00-\uffef]/.test(ch);
}

// Reconstruct clean reading order from RapidOCR text boxes (group same visual line, sort L->R, smart spacing)
function formatOcrBoxes(items) {
  if (!Array.isArray(items) || items.length === 0) return '';

  const boxes = items
    .filter((it) => it && typeof it.text === 'string' && it.text.trim())
    .map((it) => {
      const pts = Array.isArray(it.box) && it.box.length === 4 ? it.box : [[0, 0], [1, 0], [1, 1], [0, 1]];
      const xs = pts.map((p) => Number(p[0]) || 0);
      const ys = pts.map((p) => Number(p[1]) || 0);
      const minX = Math.min(...xs);
      const maxX = Math.max(...xs);
      const minY = Math.min(...ys);
      const maxY = Math.max(...ys);
      return {
        text: it.text.trim(),
        minX,
        maxX,
        minY,
        maxY,
        cy: (minY + maxY) / 2,
        h: Math.max(1, maxY - minY)
      };
    });

  if (boxes.length === 0) return '';

  boxes.sort((a, b) => a.minY - b.minY || a.minX - b.minX);

  const lines = [];
  for (const box of boxes) {
    let matchedLine = null;
    for (const line of lines) {
      const avgCy = line.cySum / line.items.length;
      const avgH = line.hSum / line.items.length;
      const tol = Math.max(8, Math.min(avgH, box.h) * 0.55);
      if (Math.abs(box.cy - avgCy) <= tol) {
        matchedLine = line;
        break;
      }
    }
    if (matchedLine) {
      matchedLine.items.push(box);
      matchedLine.cySum += box.cy;
      matchedLine.hSum += box.h;
    } else {
      lines.push({ items: [box], cySum: box.cy, hSum: box.h });
    }
  }

  lines.sort((a, b) => a.cySum / a.items.length - b.cySum / b.items.length);

  const outLines = [];
  for (const line of lines) {
    line.items.sort((a, b) => a.minX - b.minX);
    let text = '';
    for (let i = 0; i < line.items.length; i++) {
      const cur = line.items[i].text;
      if (!text) {
        text = cur;
        continue;
      }
      const prevChar = text[text.length - 1];
      const nextChar = cur[0];
      const gap = line.items[i].minX - line.items[i - 1].maxX;
      const needsSpace =
        (!isCjkChar(prevChar) && !isCjkChar(nextChar)) ||
        gap > line.items[i].h * 0.65;
      text += (needsSpace ? ' ' : '') + cur;
    }
    if (text.trim()) outLines.push(text.trim());
  }

  return outLines.join('\n').trim();
}

function flushQueue() {
  if (!proc || !ready || pending || queue.length === 0) return;
  const job = queue.shift();
  pending = job;
  job.timer = setTimeout(() => {
    if (pending === job) {
      pending = null;
      stop();
      start();
      job.reject(new Error('RapidOCR 识别超时'));
      flushQueue();
    }
  }, job.timeoutMs || 12000);
  try {
    proc.stdin.write(JSON.stringify(job.payload) + '\n');
  } catch (err) {
    clearTimeout(job.timer);
    pending = null;
    job.reject(err);
    flushQueue();
  }
}

function start() {
  if (proc || !isAvailable()) return false;
  stopping = false;
  ready = false;
  stdoutBuf = '';

  const logicalCores = (os.cpus() || []).length || 4;
  // 3-4 threads avoids OpenMP contention spikes on modern hybrid/desktop CPUs
  const optimalThreads = logicalCores >= 8 ? 3 : Math.max(2, Math.min(4, logicalCores));

  const args = [
    `--models=${RAPID_MODELS}`,
    '--det=ch_PP-OCRv4_det_infer.onnx',
    '--cls=ch_ppocr_mobile_v2.0_cls_infer.onnx',
    '--rec=rec_ch_PP-OCRv4_infer.onnx',
    '--keys=dict_chinese.txt',
    '--padding=12',
    '--maxSideLen=1280',
    '--boxScoreThresh=0.45',
    '--boxThresh=0.3',
    '--unClipRatio=1.65',
    '--doAngle=0',
    '--mostAngle=0',
    `--numThread=${optimalThreads}`,
    '--ensureAscii=0'
  ];

  const child = spawn(RAPID_EXE, args, {
    cwd: RAPID_DIR,
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'ignore']
  });
  proc = child;

  child.stdout.on('data', (chunk) => {
    stdoutBuf += chunk.toString('utf8');
    let nl;
    while ((nl = stdoutBuf.indexOf('\n')) !== -1) {
      const line = stdoutBuf.slice(0, nl).trim();
      stdoutBuf = stdoutBuf.slice(nl + 1);
      if (!line) continue;

      if (!ready && line.includes('OCR init completed')) {
        ready = true;
        const waiters = readyWaiters.splice(0);
        for (const w of waiters) w.resolve(true);
        flushQueue();
        // Warm up ONNX det+rec kernels once after startup if no real OCR is queued
        setTimeout(() => runSilentKeepWarm(), 400);
        startKeepWarmLoop();
        continue;
      }

      if (line.startsWith('{') && pending) {
        const job = pending;
        pending = null;
        clearTimeout(job.timer);
        try {
          const parsed = JSON.parse(line);
          job.resolve(parsed);
        } catch (e) {
          job.reject(new Error('RapidOCR 输出解析失败'));
        }
        flushQueue();
      }
    }
  });

  child.on('exit', () => {
    stopKeepWarmLoop();
    if (proc === child) {
      proc = null;
      ready = false;
    }
    const waiters = readyWaiters.splice(0);
    for (const w of waiters) w.resolve(false);
    if (pending) {
      const job = pending;
      pending = null;
      clearTimeout(job.timer);
      job.reject(new Error('RapidOCR 进程已退出'));
    }
    while (queue.length > 0) {
      const q = queue.shift();
      q.reject(new Error('RapidOCR 进程已退出'));
    }
  });

  return true;
}

function stop() {
  stopping = true;
  ready = false;
  stopKeepWarmLoop();
  if (proc) {
    try { proc.kill(); } catch {}
    proc = null;
  }
  const waiters = readyWaiters.splice(0);
  for (const w of waiters) w.resolve(false);
  if (pending) {
    clearTimeout(pending.timer);
    pending.reject(new Error('RapidOCR 已停止'));
    pending = null;
  }
  while (queue.length > 0) {
    const q = queue.shift();
    q.reject(new Error('RapidOCR 已停止'));
  }
}

function waitUntilReady(timeoutMs = 8000) {
  if (ready && proc) return Promise.resolve(true);
  if (!isAvailable()) return Promise.resolve(false);
  if (!proc) start();
  return new Promise((resolve) => {
    const entry = { resolve: null };
    const timer = setTimeout(() => {
      const idx = readyWaiters.indexOf(entry);
      if (idx !== -1) readyWaiters.splice(idx, 1);
      resolve(false);
    }, timeoutMs);
    entry.resolve = (val) => {
      clearTimeout(timer);
      resolve(val);
    };
    readyWaiters.push(entry);
  });
}

async function recognizeFile(imagePath, timeoutMs = 12000) {
  const t0 = Date.now();
  lastRealOcrAt = t0;
  const ok = await waitUntilReady(8000);
  if (!ok) {
    throw new Error('RapidOCR 引擎未就绪');
  }
  const raw = await new Promise((resolve, reject) => {
    // Prioritize real user OCR ahead of any queued background keep-warm job
    const insertIdx = queue.findIndex((q) => q.isKeepWarm);
    const job = { payload: { image_path: imagePath }, timeoutMs, resolve, reject, timer: null };
    if (insertIdx !== -1) queue.splice(insertIdx, 0, job);
    else queue.push(job);
    flushQueue();
  });
  lastRealOcrAt = Date.now();

  if (raw.code === 101) {
    return {
      mode: 'local',
      engine: 'PP-OCRv4 高精度离线 OCR',
      text: '',
      latencyMs: Date.now() - t0
    };
  }
  if (raw.code !== 100) {
    throw new Error(`RapidOCR 识别失败 (code ${raw.code}): ${raw.data || ''}`);
  }

  return {
    mode: 'local',
    engine: 'PP-OCRv4 高精度离线 OCR',
    text: formatOcrBoxes(raw.data),
    latencyMs: Date.now() - t0
  };
}

module.exports = {
  isAvailable,
  start,
  stop,
  recognizeFile
};
