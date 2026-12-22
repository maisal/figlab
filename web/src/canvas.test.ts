// @vitest-environment happy-dom
import { expect, it, vi } from "vitest";
import { Painter } from "./canvas";

it("draws each stroke with the RGB channels from FLDG version 2", () => {
  const data = new DataView(new ArrayBuffer(58 + 2 * 48 + 16));
  data.setUint32(0, 0x464c4447); // FLDG
  data.setUint16(4, 2, true);
  data.setFloat64(6, 200, true);
  data.setFloat64(14, 150, true);
  data.setUint32(54, 2, true);
  let start = 58;
  for (const rgb of [0x1f77b4, 0x000000]) {
    data.setUint32(start, 0x02000000 | rgb);
    data.setFloat64(start + 4, 1, true);
    data.setUint32(start + 12, 2, true);
    data.setFloat64(start + 32, 100, true);
    data.setFloat64(start + 40, 75, true);
    start += 48;
  }
  data.setUint32(start, 0x464c5458); // FLTX
  data.setUint16(start + 4, 1, true);
  data.setUint16(start + 6, 2048, true);

  const colors: string[] = [];
  const context = {
    strokeStyle: "",
    fillRect: vi.fn(),
    translate: vi.fn(),
    scale: vi.fn(),
    beginPath: vi.fn(),
    moveTo: vi.fn(),
    lineTo: vi.fn(),
    stroke() {
      colors.push(this.strokeStyle);
    },
  };
  const canvas = document.createElement("canvas");
  Object.defineProperty(canvas, "getContext", { value: () => context });
  const painter = new Painter();
  painter.paint(canvas, data);
  expect(context.beginPath).toHaveBeenCalledTimes(2);
  expect(context.lineTo).toHaveBeenCalledWith(100, 75);
  expect(colors).toEqual(["rgb(31,119,180)", "rgb(0,0,0)"]);
  // A 200 x 150 pt page fits a 600 x 300 pixel canvas at 2 px/pt.
  // The page starts 100 px from the left edge.
  data.setFloat64(22, 10, true);
  data.setFloat64(30, 20, true);
  data.setFloat64(38, 180, true);
  data.setFloat64(46, 100, true);
  data.setUint8(58, 0); // Put the first stroke on the axis layer.
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 600 / devicePixelRatio, 300 / devicePixelRatio),
  );
  const axes = document.createElement("canvas");
  const series = document.createElement("canvas");
  const base = { ...context, stroke: vi.fn() };
  const trace = { ...context, stroke: vi.fn(), rect: vi.fn(), clip: vi.fn() };
  Object.defineProperty(axes, "getContext", { value: () => base });
  Object.defineProperty(series, "getContext", { value: () => trace });
  const plot = painter.paint(canvas, data, { axes, series });
  expect(plot).toEqual({ x: 120, y: 40, width: 360, height: 200 });
  expect(base.stroke).toHaveBeenCalledOnce();
  expect(trace.stroke).toHaveBeenCalledOnce();
  expect(base.strokeStyle).toBe("rgb(31,119,180)");
  expect(trace.strokeStyle).toBe("rgb(0,0,0)");
  expect(trace.rect).toHaveBeenCalledWith(10, 20, 180, 100);
  expect(trace.clip).toHaveBeenCalledOnce();
  data.setUint16(4, 1, true);
  expect(() => {
    painter.paint(canvas, data);
  }).toThrow("Unsupported figure format.");
});
