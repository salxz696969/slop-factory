// Stack, the mascot. Written by `the_phone_has_the_same_drawings` in rust-ui/src/mascot.rs.
const BODY = `<rect x="78" y="184" width="27" height="19" rx="8" fill="var(--sl-d)" stroke="var(--sl-k)" stroke-width="7"/><rect x="137" y="184" width="27" height="19" rx="8" fill="var(--sl-d)" stroke="var(--sl-k)" stroke-width="7"/>
<path d="M61 184V75L88 94V75L115 94V75L133 87V38H158V84C158 91 166 91 166 84V77C166 66 181 66 181 77V184Q181 192 173 192H69Q61 192 61 184Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/>
<path d="M177.500 84V184Q177.500 188.500 173 188.500H69Q64.500 188.500 64.500 184V178C100 182 146 180 160 162C171 147 170 116 177.500 84Z" fill="var(--sl-d)"/>
<rect x="136.500" y="52" width="18" height="11" fill="var(--sl-h)"/><rect x="128" y="29" width="35" height="14" rx="6" fill="var(--sl-s)" stroke="var(--sl-k)" stroke-width="7"/>
<path d="M69 122V91" fill="none" stroke="var(--sl-w)" stroke-opacity=".7" stroke-width="6" stroke-linecap="round"/>
<g fill="var(--sl-h)"><rect x="75" y="163" width="15" height="13" rx="3.500"/><rect x="96" y="163" width="15" height="13" rx="3.500"/><rect x="131" y="163" width="15" height="13" rx="3.500"/></g><ellipse cx="89" cy="136" rx="8" ry="5" fill="var(--sl-r)" fill-opacity=".55"/><ellipse cx="153" cy="136" rx="8" ry="5" fill="var(--sl-r)" fill-opacity=".55"/>`;
const EYES = `<ellipse cx="103" cy="118" rx="8" ry="11" fill="var(--sl-k)"/><ellipse cx="139" cy="118" rx="8" ry="11" fill="var(--sl-k)"/>
<circle cx="106" cy="113" r="3.2" fill="var(--sl-w)"/><circle cx="142" cy="113" r="3.2" fill="var(--sl-w)"/>`;
const SHUT = `<path d="M94 119Q103 126 112 119M130 119Q139 126 148 119" fill="none" stroke="var(--sl-k)" stroke-width="6" stroke-linecap="round"/>`;
// What lies behind the body, the face without its eyes, and what lies before it.
const SCENES = {
  hello: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M160 140C182 136 196 118 200 98C203 84 220 88 219 102C216 130 196 156 164 162Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M222 74L229 64M232 90L243 87M208 72L207 60" stroke="var(--sl-h)" stroke-width="6" stroke-linecap="round"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M112 134Q121 147 130 134Z" fill="var(--sl-k)" stroke="var(--sl-k)" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="var(--sl-r)"/>`,
    ``,
    EYES,
  ],
  sleep: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M164 136C182 140 196 150 200 162C203 173 190 178 183 169C178 161 166 158 156 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M192 78H206L192 94H206" fill="none" stroke="var(--sl-a)" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><path d="M210 44H231L210 66H231" fill="none" stroke="var(--sl-a)" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>`,
    `<ellipse cx="121" cy="138" rx="5" ry="6" fill="var(--sl-k)"/>`,
    ``,
    SHUT,
  ],
  search: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M106 142Q113 136 120 142" fill="none" stroke="var(--sl-k)" stroke-width="6" stroke-linecap="round"/>`,
    `<path d="M160 146L184 176" stroke="var(--sl-k)" stroke-width="19" stroke-linecap="round"/><path d="M162 148L183 175" stroke="var(--sl-h)" stroke-width="8" stroke-linecap="round"/>
<path d="M160 180C172 172 180 166 190 158C200 152 209 163 201 172C194 181 182 187 170 188Z" fill="var(--sl-b)"/><path d="M178 167C183 164 187 161 190 158C200 152 209 163 201 172C196 178 189 183 181 185" fill="none" stroke="var(--sl-k)" stroke-width="7" stroke-linecap="round"/>
<circle cx="143" cy="120" r="27" fill="var(--sl-w)" stroke="var(--sl-k)" stroke-width="8"/><circle cx="143" cy="120" r="21" fill="var(--sl-a)" fill-opacity=".28"/>
<ellipse cx="143" cy="121" rx="11" ry="14" fill="var(--sl-k)"/><circle cx="147" cy="114" r="4.4" fill="var(--sl-w)"/>
<path d="M126 113C128 106 133 102 138 100" fill="none" stroke="var(--sl-w)" stroke-width="5" stroke-linecap="round"/>`,
    `<ellipse cx="99" cy="118" rx="7" ry="10" fill="var(--sl-k)"/><circle cx="102" cy="113" r="3" fill="var(--sl-w)"/>`,
  ],
  work: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M160 140C180 138 192 126 196 112C200 100 215 105 213 118C209 140 192 158 164 162Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M206 118L212 66" stroke="var(--sl-k)" stroke-width="15" stroke-linecap="round"/><path d="M206 116L212 70" stroke="var(--sl-t)" stroke-width="5" stroke-linecap="round"/>
<path d="M194 70C188 54 198 40 212 40L208 56L218 62L230 52C234 66 224 80 208 78Z" fill="var(--sl-g)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M112 134Q121 147 130 134Z" fill="var(--sl-k)" stroke="var(--sl-k)" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="var(--sl-r)"/>`,
    `<path d="M22 197H218" stroke="var(--sl-k)" stroke-width="15" stroke-linecap="round"/><path d="M24 196H216" stroke="var(--sl-g)" stroke-width="5" stroke-linecap="round"/>
<g fill="var(--sl-w)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"><rect x="26" y="166" width="30" height="26" rx="5"/></g><path d="M41 168V178" stroke="var(--sl-h)" stroke-width="7"/>`,
    EYES,
  ],
  oops: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M164 136C182 140 196 150 200 162C203 173 190 178 183 169C178 161 166 158 156 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M36 100L24 92M34 118H20M196 90L208 80M204 108L219 106" stroke="var(--sl-r)" stroke-width="6" stroke-linecap="round"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M94 110L110 126M110 110L94 126M131 110L147 126M147 110L131 126" stroke="var(--sl-k)" stroke-width="6.5" stroke-linecap="round"/>
<path d="M105 145C109 138 114 138 118 143C122 148 127 148 132 141" fill="none" stroke="var(--sl-k)" stroke-width="6" stroke-linecap="round"/>`,
    `<g transform="rotate(24 160 84)"><rect x="140" y="78" width="38" height="15" rx="7.5" fill="var(--sl-p)" stroke="var(--sl-k)" stroke-width="5"/><path d="M155 82V89M163 82V89" stroke="var(--sl-k)" stroke-width="3" stroke-linecap="round"/></g><path d="M170 208L184 180L198 208Z" fill="var(--sl-h)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"/><path d="M184 190V198" stroke="var(--sl-k)" stroke-width="5" stroke-linecap="round"/><circle cx="184" cy="203.5" r="2.4" fill="var(--sl-k)"/>`,
    ``,
  ],
  offline: [
    ``,
    `<path d="M112 143Q121 135 130 143" fill="none" stroke="var(--sl-k)" stroke-width="6" stroke-linecap="round"/>`,
    `<path d="M54 172C30 176 14 188 6 204" fill="none" stroke="var(--sl-k)" stroke-width="13" stroke-linecap="round"/><path d="M54 172C30 176 14 188 6 204" fill="none" stroke="var(--sl-t)" stroke-width="4.5" stroke-linecap="round"/><path d="M92 160H104M92 174H104" stroke="var(--sl-k)" stroke-width="7" stroke-linecap="round"/><rect x="62" y="150" width="32" height="34" rx="9" fill="var(--sl-h)" stroke="var(--sl-k)" stroke-width="7"/><path d="M58 140C48 150 46 164 56 174C64 181 74 172 68 163C64 157 70 152 78 150Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"/><path d="M186 172C210 176 226 188 234 204" fill="none" stroke="var(--sl-k)" stroke-width="13" stroke-linecap="round"/><path d="M186 172C210 176 226 188 234 204" fill="none" stroke="var(--sl-t)" stroke-width="4.5" stroke-linecap="round"/><rect x="134" y="150" width="40" height="34" rx="9" fill="var(--sl-h)" stroke="var(--sl-k)" stroke-width="7"/><path d="M141 160H150M141 174H150" stroke="var(--sl-k)" stroke-width="6" stroke-linecap="round"/><path d="M182 140C194 150 198 164 188 174C180 181 169 172 174 163C178 157 172 152 164 150Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"/><path d="M119 152V146M119 188V182M112 167H109M126 167H129" stroke="var(--sl-r)" stroke-width="5" stroke-linecap="round"/>`,
    EYES,
  ],
  done: [
    `<path d="M80 140C58 136 44 118 40 98C37 84 20 88 21 102C24 130 44 156 76 162Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M160 140C182 136 196 118 200 98C203 84 220 88 219 102C216 130 196 156 164 162Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><g stroke-width="7" stroke-linecap="round"><path d="M44 58L52 66" stroke="var(--sl-a)"/><path d="M196 52L188 62" stroke="var(--sl-r)"/><path d="M66 30L70 40" stroke="var(--sl-h)"/><path d="M178 24L174 34" stroke="var(--sl-b)"/></g><circle cx="26" cy="66" r="5" fill="var(--sl-h)"/><circle cx="216" cy="68" r="5" fill="var(--sl-a)"/><rect x="204" y="34" width="10" height="10" rx="2" transform="rotate(20 209 39)" fill="var(--sl-p)"/><rect x="28" y="38" width="10" height="10" rx="2" transform="rotate(-18 33 43)" fill="var(--sl-r)"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M112 134Q121 147 130 134Z" fill="var(--sl-k)" stroke="var(--sl-k)" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="var(--sl-r)"/>`,
    ``,
    EYES,
  ],
  folder: [
    `<circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M112 134Q121 147 130 134Z" fill="var(--sl-k)" stroke="var(--sl-k)" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="var(--sl-r)"/>`,
    `<path d="M70 160C70 155 73 152 78 152H98L107 160H164C169 160 172 163 172 168V200C172 205 169 208 164 208H78C73 208 70 205 70 200Z" fill="var(--sl-h)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/>
<path d="M74 176H168V200C168 202 166 204 164 204H78C76 204 74 202 74 200Z" fill="var(--sl-w)" fill-opacity=".35"/><path d="M121 180V198M112 189H130" stroke="var(--sl-k)" stroke-width="6" stroke-linecap="round"/>
<path d="M58 146C46 156 46 172 58 180C68 186 82 186 82 177C82 169 70 170 68 164C67 158 74 154 80 152Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"/><path d="M182 146C196 156 196 172 184 180C174 186 160 186 160 177C160 169 172 170 174 164C175 158 168 154 162 152Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"/>`,
    EYES,
  ],
  lock: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M112 134Q121 147 130 134Z" fill="var(--sl-k)" stroke="var(--sl-k)" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="var(--sl-r)"/>`,
    `<path d="M160 138C184 138 196 140 206 146C216 152 210 166 199 162C188 158 178 160 160 164Z" fill="var(--sl-b)"/><path d="M168 138C186 138 196 140 206 146C216 152 210 166 199 162C188 158 180 160 168 163" fill="none" stroke="var(--sl-k)" stroke-width="7" stroke-linecap="round"/>
<g transform="rotate(-28 200 120)"><path d="M200 118V176H213M200 160H210" fill="none" stroke="var(--sl-k)" stroke-width="17" stroke-linejoin="round" stroke-linecap="round"/><path d="M200 118V176H213M200 160H210" fill="none" stroke="var(--sl-h)" stroke-width="6.5" stroke-linejoin="round" stroke-linecap="round"/>
<circle cx="200" cy="100" r="22" fill="var(--sl-h)" stroke="var(--sl-k)" stroke-width="7"/><circle cx="200" cy="96" r="7" fill="var(--sl-k)"/></g>
<path d="M190 148C198 142 210 146 211 154C212 163 202 167 195 163Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="6" stroke-linejoin="round"/>`,
    EYES,
  ],
  chart: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M202 120V204" stroke="var(--sl-k)" stroke-width="15" stroke-linecap="round"/><path d="M202 122V202" stroke="var(--sl-t)" stroke-width="5" stroke-linecap="round"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M112 134Q121 147 130 134Z" fill="var(--sl-k)" stroke="var(--sl-k)" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="var(--sl-r)"/>`,
    `<rect x="166" y="48" width="70" height="62" rx="11" fill="var(--sl-w)" stroke="var(--sl-k)" stroke-width="7"/><g stroke-width="10" stroke-linecap="round"><path d="M183 94V88" stroke="var(--sl-a)"/><path d="M201 94V76" stroke="var(--sl-h)"/><path d="M219 94V65" stroke="var(--sl-r)"/></g>
<path d="M156 142C178 138 192 138 202 142C212 148 208 162 197 160C186 158 176 160 156 164Z" fill="var(--sl-b)"/><path d="M168 140C182 138 194 138 202 142C212 148 208 162 197 160C186 158 178 160 168 162" fill="none" stroke="var(--sl-k)" stroke-width="7" stroke-linecap="round"/>`,
    EYES,
  ],
  idea: [
    `<path d="M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M160 140C180 138 190 126 194 112C198 100 213 105 211 118C207 140 192 158 164 162Z" fill="var(--sl-b)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M202 28C185 28 176 41 177 54C178 65 188 70 190 82H214C216 70 226 65 227 54C228 41 219 28 202 28Z" fill="var(--sl-h)" stroke="var(--sl-k)" stroke-width="7" stroke-linejoin="round"/><path d="M188 50C189 44 193 40 198 39" fill="none" stroke="var(--sl-w)" stroke-width="5" stroke-linecap="round"/><rect x="189" y="82" width="26" height="15" rx="6" fill="var(--sl-g)" stroke="var(--sl-k)" stroke-width="6"/><path d="M172 38L165 31M202 18V8M232 38L239 31" stroke="var(--sl-h)" stroke-width="6" stroke-linecap="round"/><circle cx="147" cy="16" r="8" fill="var(--sl-s)" fill-opacity=".9"/><circle cx="158" cy="11" r="6" fill="var(--sl-s)" fill-opacity=".7"/>`,
    `<path d="M112 134Q121 147 130 134Z" fill="var(--sl-k)" stroke="var(--sl-k)" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="var(--sl-r)"/>`,
    ``,
    EYES,
  ],
};

/** A picture of Stack, `side` points wide and high. */
export function mascot(scene, side = 132) {
  const [back, face, front, eyes] = SCENES[scene];
  return `<svg class="mascot" width="${side}" height="${side}" viewBox="-6 0 252 252" fill="none" aria-hidden="true"><ellipse cx="120" cy="206" rx="78" ry="9" fill="var(--sl-k)" fill-opacity=".18"/>${back}${BODY}${face}<g class="sl-eyes">${eyes}</g>${front}</svg>`;
}
