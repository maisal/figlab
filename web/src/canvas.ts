// The Rust encoder and this reader share docs/draw-data.md. The view is
// borrowed for one synchronous draw. Keep glyph paths and painted images only.
class Reader {
  offset = 0;
  constructor(readonly data: DataView) {}
  byte() {
    return this.data.getUint8(this.offset++);
  }
  u32() {
    const n = this.data.getUint32(this.offset, true);
    this.offset += 4;
    return n;
  }
  f32() {
    const n = this.data.getFloat32(this.offset, true);
    this.offset += 4;
    return n;
  }
  pt() {
    const n = this.data.getFloat64(this.offset, true);
    this.offset += 8;
    return n;
  }
  header(magic: string, expectedVersion: number) {
    const tag = String.fromCharCode(
      this.byte(),
      this.byte(),
      this.byte(),
      this.byte(),
    );
    const version = this.data.getUint16(this.offset, true);
    this.offset += 2;
    if (tag !== magic || version !== expectedVersion)
      throw new Error("Unsupported figure format.");
  }
}

function outline(reader: Reader, path: Path2D | undefined) {
  const count = reader.u32();
  for (let i = 0; i < count; ++i) {
    const op = reader.byte();
    if (!path) {
      const bytes = [8, 8, 16, 24, 0][op];
      if (bytes === undefined) throw new Error("Unknown glyph command.");
      reader.offset += bytes;
      continue;
    }
    switch (op) {
      case 0:
        path.moveTo(reader.f32(), reader.f32());
        break;
      case 1:
        path.lineTo(reader.f32(), reader.f32());
        break;
      case 2:
        path.quadraticCurveTo(
          reader.f32(),
          reader.f32(),
          reader.f32(),
          reader.f32(),
        );
        break;
      case 3:
        path.bezierCurveTo(
          reader.f32(),
          reader.f32(),
          reader.f32(),
          reader.f32(),
          reader.f32(),
          reader.f32(),
        );
        break;
      case 4:
        path.closePath();
        break;
      default:
        throw new Error("Unknown glyph command.");
    }
  }
}

function labels(
  reader: Reader,
  ctx: CanvasRenderingContext2D,
  paths: Map<number, Path2D>,
) {
  reader.header("FLTX", 1);
  const units = reader.data.getUint16(reader.offset, true);
  reader.offset += 2;
  const outlines = reader.u32();
  const runs = reader.u32();
  for (let i = 0; i < outlines; ++i) {
    const id = reader.u32();
    const path = paths.has(id) ? undefined : new Path2D();
    outline(reader, path);
    if (path) paths.set(id, path);
  }
  for (let i = 0; i < runs; ++i) {
    if (reader.byte() !== 0 || units === 0)
      throw new Error("Unsupported label font.");
    const scale = reader.pt() / units;
    ctx.save();
    ctx.translate(reader.pt(), reader.pt());
    ctx.rotate((reader.pt() * Math.PI) / 180);
    reader.offset += 24; // Advance, ascent and descent were used during layout.
    const length = reader.u32();
    reader.offset += length;
    const glyphs = reader.u32();
    for (let j = 0; j < glyphs; ++j) {
      const path = paths.get(reader.u32());
      if (!path) throw new Error("Missing glyph outline.");
      reader.offset += 8; // Cluster byte range in the original text.
      ctx.save();
      ctx.translate(reader.pt(), reader.pt());
      ctx.scale(scale, -scale);
      ctx.fill(path);
      ctx.restore();
    }
    ctx.restore();
  }
}

export type PlotRect = { x: number; y: number; width: number; height: number };
type Layers = { axes: HTMLCanvasElement; series: HTMLCanvasElement };

/** One painter per active Arimo face. Scale the whole page, including its margins. */
export class Painter {
  private readonly paths = new Map<number, Path2D>();

  paint(canvas: HTMLCanvasElement, data: DataView, layers?: Layers): PlotRect {
    const reader = new Reader(data);
    reader.header("FLDG", 2);
    const w = reader.pt();
    const h = reader.pt();
    const x = reader.pt();
    const y = reader.pt();
    const width = reader.pt();
    const height = reader.pt();
    const rect = canvas.getBoundingClientRect();
    canvas.width = Math.max(1, Math.round(rect.width * devicePixelRatio));
    canvas.height = Math.max(1, Math.round(rect.height * devicePixelRatio));
    const scale = Math.min(canvas.width / w, canvas.height / h);
    const left = (canvas.width - w * scale) / 2;
    const top = (canvas.height - h * scale) / 2;
    const prepare = (target: HTMLCanvasElement, background: boolean) => {
      if (target !== canvas) {
        target.width = canvas.width;
        target.height = canvas.height;
      }
      const ctx = target.getContext("2d");
      if (!ctx) throw new Error("Canvas is unavailable.");
      if (background) {
        ctx.fillStyle = "white";
        ctx.fillRect(0, 0, canvas.width, canvas.height);
      }
      ctx.translate(left, top);
      ctx.scale(scale, scale);
      ctx.lineJoin = "round";
      ctx.fillStyle = "black";
      return ctx;
    };
    const axes = prepare(layers?.axes ?? canvas, true);
    const series = layers ? prepare(layers.series, false) : axes;
    if (layers) {
      series.beginPath();
      series.rect(x, y, width, height);
      series.clip();
    }
    const strokes = reader.u32();
    for (let i = 0; i < strokes; ++i) {
      const ctx = reader.byte() === 2 ? series : axes;
      const rgb = [reader.byte(), reader.byte(), reader.byte()].join(",");
      ctx.strokeStyle = `rgb(${rgb})`;
      ctx.lineWidth = reader.pt();
      const count = reader.u32();
      ctx.beginPath();
      for (let j = 0; j < count; ++j) {
        if (j === 0) ctx.moveTo(reader.pt(), reader.pt());
        else ctx.lineTo(reader.pt(), reader.pt());
      }
      ctx.stroke();
    }
    labels(reader, axes, this.paths);
    if (reader.offset !== data.byteLength)
      throw new Error("Unexpected figure data.");
    return {
      x: left + x * scale,
      y: top + y * scale,
      width: width * scale,
      height: height * scale,
    };
  }
}
