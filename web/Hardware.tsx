import { memo } from 'react'
import type { Kind } from './model'

const range = (length: number) => Array.from({ length }, (_, i) => i)

// A projected height field on the laptop display.
function terrain(x: number, z: number) {
  const a = x * 0.055 + z * 0.09
  const peak = (u: number, v: number, w: number) => Math.exp(-((x - u) ** 2 / w + (z - v) ** 2 / 85))
  const h = 39 * peak(132, 13, 950) + 25 * peak(57, 21, 650) + 19 * peak(190, 22, 450)
  return (
    49 +
    z * 1.52 -
    h +
    Math.sin(a * 2.4) * 3 +
    Math.cos(a * 1.2) * 5 +
    Math.sin(x * 0.22 - z * 0.6) * h * 0.07
  )
}
const rows = range(39).map((z) => range(73).map((n) => `${n * 3},${terrain(n * 3, z).toFixed(1)}`))
function Landscape() {
  return (
    <g clipPath="url(#screen)" strokeWidth=".6">
      {rows.map((row, z) => (
        <g key={z}>
          <path
            d={`M${row.join(' ')} L216 130H0Z`}
            fill="var(--art-bg)"
            fillOpacity=".87"
            strokeOpacity={0.48 + z * 0.012}
          />
          {z > 0 && <path strokeOpacity=".38" d={row.map((p, i) => `M${rows[z - 1][i]}L${p}`).join('')} />}
        </g>
      ))}
    </g>
  )
}
function Laptop() {
  return (
    <>
      <path d="M43 176L258 218 350 173v5l-92 46L43 182Z" fill="var(--art-bg)" />
      <path d="M258 218v6m12-9 19-9m3-2 4-2m12-6 9-4m6-3 10-5M125 195l53 10" strokeWidth="1.5" />
      <g transform="matrix(1 .195 -.868 .425 135 131)">
        <rect width="215" height="106" rx="4" fill="var(--art-bg)" strokeWidth="1.6" />
        <rect x="3" y="3" width="209" height="100" rx="4" fill="url(#glint)" strokeOpacity=".55" />
        {range(6).map((r) => (
          <g key={r} transform={`translate(11 ${11 + r * 9.7})`}>
            {range(17).map((c) =>
              r === 5 && c > 3 && c < 10 ? null : (
                <rect
                  key={c}
                  x={c * 11.4}
                  width={r === 5 && c === 3 ? 78 : 9.5}
                  height="7.5"
                  rx="1"
                  fill="var(--art-bg)"
                  strokeWidth=".8"
                />
              ),
            )}
            <path d="M0 8.5H193" opacity=".35" />
          </g>
        ))}
        <rect x="65" y="73" width="67" height="26" rx="2" fill="var(--art-bg)" />
        <path d="M11 7h76m42 0h76M9 100h194" opacity=".6" />
      </g>
      <g transform="matrix(1 .195 -.17 1 155 13)">
        <path d="M3 0l4-2h207q5 0 5 5v110l-4 5" fill="var(--art-bg)" />
        <rect width="215" height="118" rx="4" fill="var(--art-bg)" strokeWidth="1.5" />
        <rect x="5" y="5" width="205" height="105" rx="1" fill="url(#glint)" strokeOpacity=".8" />
        <Landscape />
        <circle cx="107" cy="2.5" r=".65" />
        <path d="M6 112h203m-117 2h31" opacity=".6" />
      </g>
    </>
  )
}

function Tower({ server }: { server: boolean }) {
  return (
    <g transform="translate(125,46)">
      <path d="M0 0L88-33 189-10 101 23Z" fill="url(#glint)" />
      {range(10).map((n) => (
        <path key={n} d={`M${23 + n * 8} ${2 + n * 1.8}l65-25`} opacity=".4" />
      ))}
      <g transform="matrix(1 .228 0 1 0 0)" fill="var(--art-bg)">
        <rect width="101" height="145" />
        {server
          ? range(8).map((i) => (
              <g key={i} transform={`translate(6,${6 + i * 17})`}>
                <rect width="89" height="14" />
                <path d="M5 5h55M5 9h55" opacity=".6" />
                <circle cx="80" cy="7" r="2" fill="currentColor" />
              </g>
            ))
          : range(2).map((i) => (
              <g key={i} transform={`translate(50,${38 + i * 68})`}>
                <circle r="30" />
                <circle r="8" />
                {range(12).map((n) => (
                  <path
                    key={n}
                    transform={`rotate(${n * 30})`}
                    d="M0 8Q16 17 7 28L-3 29Q5 14 0 8"
                    fill="url(#glint)"
                  />
                ))}
              </g>
            ))}
      </g>
      <g transform="matrix(1 -.375 0 1 101 23)">
        <rect width="88" height="145" fill="var(--art-bg)" />
        <rect x="6" y="6" width="76" height="132" fill="url(#glint)" />
        {range(16).map((i) => (
          <path key={i} d={`M13 ${17 + i * 3}h24m15 0h21`} opacity=".6" />
        ))}
      </g>
    </g>
  )
}
export default memo(function Hardware({ kind }: { kind: Kind }) {
  return (
    <svg className="hardware" viewBox="0 0 440 240" stroke="currentColor" fill="none" aria-hidden>
      <defs>
        <clipPath id="screen">
          <rect x="5" y="5" width="205" height="105" />
        </clipPath>
        <linearGradient id="glint" x2=".75" y2="1">
          <stop stopColor="currentColor" stopOpacity=".28" />
          <stop offset="1" stopColor="currentColor" stopOpacity=".035" />
        </linearGradient>
        <pattern
          id="plane"
          width="54"
          height="54"
          patternUnits="userSpaceOnUse"
          patternTransform="matrix(1 .195 -1 .49 0 0)"
        >
          <path d="M0 54V0H54" strokeWidth="1.2" opacity=".4" />
          <circle r="2" fill="currentColor" stroke="none" />
        </pattern>
      </defs>
      <path d="M-250 -50h900v350h-900z" fill="url(#plane)" stroke="none" opacity=".42" />
      <g opacity=".54">
        <path d="M-20 54H80l47 9M335 193l73 14h66M376 100l47-23h60M5 171l40-20" strokeDasharray="2 4" />
        {[
          [34, 54],
          [91, 95],
          [375, 32],
          [409, 207],
          [423, 77],
          [9, 197],
          [327, 219],
        ].map(([x, y]) => (
          <path key={x} d={`M${x - 4} ${y}h8m-4-4v8`} />
        ))}
      </g>
      <g className="machine" strokeWidth="1" strokeLinejoin="round">
        {kind === 'laptop' ? <Laptop /> : <Tower server={kind === 'server'} />}
      </g>
    </svg>
  )
})
