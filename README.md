# koto (仮) — 予測しやすい速さのための小さな言語

方針: 書いた通りに動く。大きな最適化(アルゴリズム、データの並べ方)はソースに書き、
CPUごとの細部(命令選択、レジスタ割り当て)だけを Cranelift バックエンドに任せる。

## 使い方
```
cargo build --release
target\release\koto.exe examples\basics.k --time               # JITで実行(koto run と同じ)
target\release\koto.exe build examples\ffi.k -o ffi.exe --time  # Windows の exe を出力
target\release\koto.exe build examples\window.k --gui -o window.exe  # ウィンドウを開く GUI プログラム
target\release\koto.exe examples\nbody.k --asm                 # 生成された機械語を見る
.\bench\run.ps1                                                # Rust 比較、JIT 対 exe、ビルド時間
```
オプション: `--opt=none|speed`(既定 speed)、`--verify`(Cranelift IR 検証を有効化)、`--linker=msvc|lld`(exe 出力時。既定は msvc)、
`--gui`(exe 出力時。Windows サブシステムで、コンソールウィンドウを出さない。開始点は同じ `main`)

### exe 出力(v0.4)
- `koto build` は Cranelift(cranelift-object)で COFF の .obj を作り、MSVC の `link.exe` でリンクする。
  リンカと SDK の場所は find-msvc-tools で探し、`%TEMP%\koto\toolchain.txt` にキャッシュする
- ランタイム(`print` / `alloc` / `free` / `clock`)は `rt/koto_rt.rs` の1ファイル。core と kernel32 だけを使う。
  JIT ではコンパイラに組み込み、exe では build.rs がそこから作る no_std の静的ライブラリ(コンパイラに埋め込み済み)をリンクする。
  同じコードなので、JIT と exe の出力は一致する
- exe は C ランタイム(DLL 版)のスタートアップから koto の `main` を呼ぶ。`main` の戻り値が終了コードになる
- 必要なもの: Visual Studio(Build Tools)の C++ ワークロード(link.exe と Windows SDK)

## 言語(v0)
- 型: `i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 bool`、`struct`、ポインタ `*T`、固定長配列 `[T; N]`、関数ポインタ `fn(..) -> T`
- 関数、`let` / `let mut`、`if`(式として使える)、`while`、`loop`、`for i in a..b`、`break`、`continue`、`return`、末尾式
- 暗黙の型変換なし。`as` で明示。リテラルは文脈から型が決まり、`1.0f32` のように接尾辞でも指定できる
- 組み込み関数: `print sqrt abs floor min max clock alloc::<T>(n) free(p) size_of::<T>()`

### C 関数の呼び出し(v0.4)
```
extern "kernel32" fn QueryPerformanceCounter(out: *i64) -> i32;   // DLL / インポートライブラリ名を指定
extern "user32" fn GetSystemMetrics(index: i32) -> i32;
extern fn cos(x: f64) -> f64;                                     // 名前なしは C ランタイム(ucrt)
```
- 引数と戻り値は数値・`bool`・ポインタ・関数ポインタ・構造体(v0.5 から。下記)。ベクトル型は不可。呼び出し規約はプラットフォームの C 規約
- JIT では `LoadLibrary` / `GetProcAddress` で解決し、exe では `<lib>.lib` をリンクする
- 文字列リテラル `"...\n"`: 読み取り専用の NUL 終端バイト列で、型は `*u8`。エスケープは `\n \t \r \0 \\ \" \xNN`
- ポインタのずらし `p + i` / `p - i`(`p[i]` のアドレス。C の出力引数に渡せる)

### Win32 ウィンドウと C との受け渡し(v0.5)
![examples/window.k](docs/window.png)

`examples/window.k` は Win32 でウィンドウを開く。プラズマ模様を koto のループで1画素ずつ DIB セクションに書き、
その上に GDI で文字と図形を描く。16 ms ごとに WM_TIMER で更新し、クリックした位置から波紋が広がる。ボタンを押すと一時停止する。
ウィンドウを閉じると終了コード 0 で終わる。exe でも JIT でも動く(JIT ではウィンドウプロシージャも JIT のコード)。

- **コールバック**: `extern fn name(..) -> T { 本体 }` は、本体を koto で書き、プラットフォームの C 呼び出し規約を使う関数になる。
  Windows や C ライブラリから関数ポインタ経由で呼べる(ウィンドウプロシージャ、`qsort` の比較関数、`EnumWindows`)。引数と戻り値は数値とポインタだけ
- **関数ポインタ型** `fn(i64, i32) -> i64`: `extern fn`(本体ありでもなしでも)の名前を値として書くと、そのアドレスになる。
  構造体のフィールドや引数に入れられ、変数に入れたものは `f(x)` で呼べる(`call_indirect`)。
  koto の普通の関数は独自の呼び出し規約(`tail`)なので、ポインタにはできない(コンパイルエラー)。
  `i64` やポインタと `as` で相互に変換できる
- **構造体の値渡し**(C 関数の呼び出しと関数ポインタ経由の呼び出しのみ。Win64 の規則):
  | 構造体の大きさ | 引数 | 戻り値 |
  |---|---|---|
  | 1, 2, 4, 8 バイト(`POINT`、`div_t` など) | 1つの整数レジスタに詰める | RAX で受け取る |
  | それ以外(`RECT`、`lldiv_t` など) | 呼び出し側のスタックにコピーし、そのアドレスを渡す | 呼び出し側のバッファのアドレスを隠れた第1引数で渡す |

  詰める・コピーするのはスタックスロットへの store/load で、ヒープは使わない。
- **定数** `const NAME: T = リテラル;`(使う場所に埋め込まれる)
- **16進リテラル** `0x00CF_0000`。16進はビットパターンとして扱い、`i32` の文脈では `0x8000_0000` も書ける(-2147483648 になる)
- **`size_of::<T>()`**: メモリ上の大きさ(`cbSize` などに使う)。整数型の文脈ではその型、それ以外は `i64`
- `for i in 0..n` の `0` のような型なしリテラルの開始値は、終了値の型になる(以前は `i64` に固定)
- `examples/ffi_struct.k` は、これらを標準出力で確かめるテスト(`div` / `lldiv` / `_cabs` / `PtInRect` / `qsort` / `EnumWindows`)

ビルド時間(window.k、約300行、koto の関数 6 個、機械語 5.9 KB):解析 0.6 ms、コード生成 4.2 ms、.obj 書き出し 0.6 ms、
link.exe 31 ms、合計 **37 ms**(rust-lld では 51 ms)。exe は 23 KB(print を使わないので書式化のコードが入らない)。
描画1回(720×405 画素、画素あたり sqrt 1回と表引き7回)は 1.2〜5.7 ms(CPU を固定せずに測定。Pコアか Eコアかでこのくらい変わる)。

**まだないもの**(v0.6 で、整数型・固定長配列・`&`・ポインタ経由のフィールドアクセスは入った。下記):
- グローバル変数(状態はヒープの `App` に置き、`GWLP_USERDATA` でウィンドウに持たせる)
- 構造体リテラルでフィールドを省略すること(`MSG { .. }` のゼロ初期化がなく、全フィールドを書く)
- 可変長引数(`wsprintfA` は整数4つの固定引数として宣言。浮動小数点数を渡すと Win64 では壊れる)
- UTF-16 文字列リテラル(`...W` の API を使えず、ASCII の `...A` 版だけ)
- 式の結果を直接呼ぶこと(`app[0].callback(x)`)。いったん変数に入れる
- exe 中の koto の関数に巻き戻し情報(`.pdata`)がない。cranelift-object が COFF 用に出力しないため。
  ふだんの実行には関係ないが、ウィンドウプロシージャの中で例外が起きたときやデバッガのスタック表示で、koto のフレームを越えて巻き戻せない
- `extern fn`(本体あり)の引数・戻り値に構造体の値は使えない(C から呼ばれる側の Win64 規則は未実装)

### 整数型、固定長配列、`&`、ポインタ経由のフィールド(v0.6)
`examples/types_arrays.k` が確かめるテスト。`examples/window.k` は Win32 の構造体を C と同じ形で宣言するように書き直し、
v0.5 の回避策(`i32` 8個の詰め物、2つの `u16` を1つの `i32` に詰める、`& 0xFFFF`、`app[0].x`、構造体ごとの `alloc`)はなくなった。

- **整数型** `i8 i16 i32 i64 u8 u16 u32 u64`。符号なしの型は比較・除算・剰余・右シフト・`min`/`max`・浮動小数点数への変換を符号なしで行う。
  演算はその幅で折り返す。広げる変換は元の型の符号で拡張する。リテラルの接尾辞は `250u8`、`0xFFu16` など。
  10進リテラルは型の範囲に入らなければエラー(`-128` は1つのリテラルなので `i8` に入る)。
  16進はビットパターンなので、`i16` の文脈の `0xFFFF` は -1 になる。`print` は `u64` を符号なしで表示する
- **固定長配列** `[T; N]`: メモリでは C と同じく要素が並ぶ(構造体のフィールドにもなる)。値としては N 個ぶんのレジスタで、関数に渡したり返したりできる。
  リテラルは `[a, b, c]` と `[x; N]`。添字が定数(リテラルか `const`)なら、範囲外はコンパイルエラーになる。
  定数ならレジスタを1つ選ぶか固定オフセットになり、変数ならアドレス計算になる(範囲は検査しない。ポインタの添字と同じ)
- **`&`**: `&x`、`&s.field`、`&a[i]`、`&p.field`(ポインタ経由)で、その場所のアドレス(`*T`)を返す
- **ローカル変数がメモリに置かれる条件**: ローカル変数はふだんレジスタにある(下の「書いた通り」の約束)。次の2つの場合だけ、その名前の変数がスタックに置かれる。
  - 関数のどこかでアドレスを取られる(`&x`、`&x.f`)
  - 中の配列が変数の添字で引かれる(`x[i]`)

  これは関数をコンパイルする前に名前で決まる。`&p[i]` のようにポインタの先を指すだけなら、`p` 自身はレジスタのままである。
  `let`(`mut` なし)の変数もアドレスは取れる。ポインタ経由の書き込みは C と同じく止めないが、名前への代入はエラーになる。
  `for` のループ変数のアドレスは取れない
- **ポインタ経由のフィールド** `p.x`: `p: *S` なら `p[0].x` と同じ(1段だけ。`app.button.left`、`p.pts[i].x` のようにつながる)
- 生成コードへの影響: 既存のサンプルは、機械語(`--asm`)も出力も v0.5 とまったく同じ。
  koto 自身のビルド時間も変わらない(Pコアに固定し9回中の最良値。vec_math 1.48 → 1.48 ms、nbody 1.60 → 1.58 ms、旧 window.k 3.31 → 3.32 ms。
  書き直した window.k は 3.12 ms)。描画1回も 1.2〜1.3 ms で変わらない

### inline fn(v0.3)
- `inline fn f(...)` は、**呼び出し箇所で必ず展開される**。コンパイラが勝手に展開することはなく、`inline` のない関数も展開されない
- 意味は普通の呼び出しと同じ。引数は呼び出し前に一度だけ評価され、本体からは自分の引数しか見えない。`return` は展開箇所の直後へのジャンプになる
- 自分自身を(間接的にも)展開しようとする再帰は、コンパイルエラーになる。`main` は inline にできない
- どこからも呼ばれない inline fn も型検査はされる(IR まで作り、機械語にはしない)

### SIMD(v0.2)
- 型: `f32x4 f32x8 i32x4 i32x8`、マスク `m32x4 m32x8`(ベクトル同士の比較の結果)
- 作り方: `f32x4(a, b, c, d)`、`splat::<f32x8>(x)`。型付けされていないリテラルは、文脈がベクトルなら全レーンに配られる(`v * 0.8`)
- レーン: `v.x .y .z .w`、`v[k]`(k は定数)。読み書きできる
- 演算: `+ - * /`、`& | ^`、比較(結果はマスク)、単項 `-`、`select(mask, a, b)`、`any(m)`、`all(m)`、`hsum(v)`(レーン0から順に足す)、
  `shuffle(v, i0, i1, i2, i3)`、`sqrt abs floor min max`、`as` による `i32xN` と `f32xN` の変換
- メモリ: `p as *f32x8` で配列をベクトルとして扱い、`pv[i]` で 32 バイトずつ load/store する
- 下げ方: 4レーンごとに 128 ビットのレジスタ1本。Cranelift 0.138 の x64 には 256 ビット型がないため、
  `f32x8` は 128 ビット2本になり、1つの演算が2命令になる(AVX のエンコーディングは使うが、幅は 128 ビット)
- `min`/`max` は `x < y ? x : y`(x86 の minps と同じ。NaN の補正はしない)

### 「書いた通り」の約束
| ソース | 生成されるもの |
|---|---|
| struct の値(ローカル、引数、戻り値) | フィールドごとのレジスタ(SSA変数)。ヒープ確保なし |
| `p[i].f` | アドレス計算1回と load/store 1回 |
| `alloc::<T>(n)` | 64バイト境界にそろえ、ゼロで埋めたメモリ。レイアウトは C と同じ順序・アラインメント |
| 配列の値 `[T; N]` | 要素ごとのレジスタ。メモリにあるもの(`p[i].arr[k]`)は load/store 1回 |
| `&x` を取られる / 変数の添字で引かれるローカル変数 | その変数だけがスタックスロットに置かれる(関数単位、名前で決まる) |
| 関数呼び出し | 本物の call(インライン化しない)。内部関数は `tail` 呼び出し規約で、小さい struct をレジスタで返す |
| 最適化 | Cranelift の命令選択、レジスタ割り当て、局所的な整理だけ。ベクトル化や並べ替えはしない |

## 構成
`src/lexer.rs` → `src/parser.rs`(AST: `src/ast.rs`)→ `src/codegen.rs`(型検査と CLIF 生成を1パスで)→ cranelift-jit

## 測定(i7-13700、全プロセスを Pコア(論理CPU 2)に固定、rustc 1.100 `-O`、7回中の最良値)
`.\bench\run.ps1` で再現できる。ハイブリッドCPUで固定しないと、Pコアで走るかEコアで走るかで最大3倍ずれる。

| koto | ビルド | koto 実行 | Rust 実行 | Rust 側 |
|---|---|---|---|---|
| particles_soa(スカラー) | 1.1 ms | 171 ms | 224 ms | 添字アクセス(境界チェックあり) |
| particles_simd4 | 1.2 ms | 75 ms | 69 ms | イテレータ版(自動ベクトル化、SSE) |
| particles_simd8 | 1.2 ms | 71 ms | 70 ms | 同上 |
| vec_math(1本の依存チェーン、スカラー) | 1.1 ms | 304 ms | 211 ms | インライン化されたスカラー |
| vec_math_inline(補助関数に `inline` を付けただけ) | 0.9 ms | 217 ms | 210 ms | 同上 |
| vec_math_simd(Vec3 を f32x4 1本に) | 1.1 ms | 315 ms | 212 ms | 同上 |
| vec3_batch(26万個 × 80パス、スカラー) | 1.5 ms | 196 ms | 85 ms | スカラー(LLVM はベクトル化しなかった) |
| vec3_batch_inline(補助関数に `inline`) | 1.3 ms | 84 ms | 84 ms | スカラー |
| vec3_batch_simd(V3x8 を関数で扱う) | 1.8 ms | 48 ms | 22 ms | std::arch の SSE intrinsics |
| vec3_batch_simd_inline(補助関数に `inline`) | 1.5 ms | 26.5 ms | 22.4 ms | 同上 |
| vec3_batch_simd_inl(関数を手で展開) | 1.8 ms | 22.5 ms | 22.3 ms / 14.3 ms | SSE / AVX intrinsics |
| nbody | 1.3 ms | 79 ms | 66 ms | スカラー |

### exe と JIT(同じ条件、7回中の最良値)
| program | JIT ビルド | exe ビルド(リンク込み) | exe サイズ | JIT 実行 | exe 実行 |
|---|---|---|---|---|---|
| vec_math | 1.1 ms | 37 ms | 40 KB | 307 ms | 315 ms |
| vec_math_inline | 0.9 ms | 34 ms | 40 KB | 217 ms | 217 ms |
| particles_soa | 1.1 ms | 33 ms | 40 KB | 170 ms | 169 ms |
| particles_simd8 | 1.1 ms | 39 ms | 40 KB | 73 ms | 78 ms |
| nbody | 1.2 ms | 35 ms | 40 KB | 79 ms | 78 ms |
| vec3_batch_simd_inline | 1.4 ms | 33 ms | 42 KB | 24 ms | 26 ms |

exe ビルド時間の大半は link.exe(約30〜35 ms)。koto 自身の処理(構文解析、コード生成、.obj 書き出し)は 2〜3 ms。
同じプログラムを rustc -O でビルドすると約 220〜260 ms かかる。

結果の数値は、どの組でもビット単位で一致する(SIMD 版も同じ演算順で書いているため)。
