(function() {
	const R = "https://unpkg.com/@ffmpeg/core@0.12.9/dist/umd/ffmpeg-core.js";
	var o;
	(function(t) {
		t.LOAD = "LOAD", t.EXEC = "EXEC", t.FFPROBE = "FFPROBE", t.WRITE_FILE = "WRITE_FILE", t.READ_FILE = "READ_FILE", t.DELETE_FILE = "DELETE_FILE", t.RENAME = "RENAME", t.CREATE_DIR = "CREATE_DIR", t.LIST_DIR = "LIST_DIR", t.DELETE_DIR = "DELETE_DIR", t.ERROR = "ERROR", t.DOWNLOAD = "DOWNLOAD", t.PROGRESS = "PROGRESS", t.LOG = "LOG", t.MOUNT = "MOUNT", t.UNMOUNT = "UNMOUNT";
	})(o || (o = {}));
	const f = /* @__PURE__ */ new Error("unknown message type"), a = /* @__PURE__ */ new Error("ffmpeg is not loaded, call `await ffmpeg.load()` first"), u = /* @__PURE__ */ new Error("failed to import ffmpeg-core.js");
	let r;
	const O = async ({ coreURL: t, wasmURL: n, workerURL: e }) => {
		const E = !r;
		try {
			t || (t = R), importScripts(t);
		} catch {
			if ((!t || t === "https://unpkg.com/@ffmpeg/core@0.12.9/dist/umd/ffmpeg-core.js") && (t = R.replace("/umd/", "/esm/")), self.createFFmpegCore = (await import(t)).default, !self.createFFmpegCore) throw u;
		}
		const s = t, c = n || t.replace(/.js$/g, ".wasm"), b = e || t.replace(/.js$/g, ".worker.js");
		return r = await self.createFFmpegCore({ mainScriptUrlOrBlob: `${s}#${btoa(JSON.stringify({
			wasmURL: c,
			workerURL: b
		}))}` }), r.setLogger((i) => self.postMessage({
			type: o.LOG,
			data: i
		})), r.setProgress((i) => self.postMessage({
			type: o.PROGRESS,
			data: i
		})), E;
	}, m = ({ args: t, timeout: n = -1 }) => {
		r.setTimeout(n), r.exec(...t);
		const e = r.ret;
		return r.reset(), e;
	}, l = ({ args: t, timeout: n = -1 }) => {
		r.setTimeout(n), r.ffprobe(...t);
		const e = r.ret;
		return r.reset(), e;
	}, D = ({ path: t, data: n }) => (r.FS.writeFile(t, n), !0), S = ({ path: t, encoding: n }) => r.FS.readFile(t, { encoding: n }), I = ({ path: t }) => (r.FS.unlink(t), !0), L = ({ oldPath: t, newPath: n }) => (r.FS.rename(t, n), !0), N = ({ path: t }) => (r.FS.mkdir(t), !0), k = ({ path: t }) => {
		const n = r.FS.readdir(t), e = [];
		for (const E of n) {
			const s = r.FS.stat(`${t}/${E}`), c = r.FS.isDir(s.mode);
			e.push({
				name: E,
				isDir: c
			});
		}
		return e;
	}, A = ({ path: t }) => (r.FS.rmdir(t), !0), p = ({ fsType: t, options: n, mountPoint: e }) => {
		const E = t, s = r.FS.filesystems[E];
		return s ? (r.FS.mount(s, n, e), !0) : !1;
	}, w = ({ mountPoint: t }) => (r.FS.unmount(t), !0);
	self.onmessage = async ({ data: { id: t, type: n, data: e } }) => {
		const E = [];
		let s;
		try {
			if (n !== o.LOAD && !r) throw a;
			switch (n) {
				case o.LOAD:
					s = await O(e);
					break;
				case o.EXEC:
					s = m(e);
					break;
				case o.FFPROBE:
					s = l(e);
					break;
				case o.WRITE_FILE:
					s = D(e);
					break;
				case o.READ_FILE:
					s = S(e);
					break;
				case o.DELETE_FILE:
					s = I(e);
					break;
				case o.RENAME:
					s = L(e);
					break;
				case o.CREATE_DIR:
					s = N(e);
					break;
				case o.LIST_DIR:
					s = k(e);
					break;
				case o.DELETE_DIR:
					s = A(e);
					break;
				case o.MOUNT:
					s = p(e);
					break;
				case o.UNMOUNT:
					s = w(e);
					break;
				default: throw f;
			}
		} catch (c) {
			self.postMessage({
				id: t,
				type: o.ERROR,
				data: c.toString()
			});
			return;
		}
		s instanceof Uint8Array && E.push(s.buffer), self.postMessage({
			id: t,
			type: n,
			data: s
		}, E);
	};
})();
