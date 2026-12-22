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
  data.setUint16(4, 1, true);
  expect(() => {
    painter.paint(canvas, data);
  }).toThrow("Unsupported figure format.");
});
