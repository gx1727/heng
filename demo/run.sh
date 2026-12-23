#!/usr/bin/env bash
# ──────────────────────────────────────────────────────────────
#  Heng 一键 demo
#
#  一条命令跑通整条工具链：
#    源码检查 → requires 分类 → 双视图 → 变更影响
#    → 编译成原生二进制 → 运行（内存后端）
#    → SQLite 持久化（跨进程）
#    → 契约测试生成 + 覆盖率闭环
#    → 契约护栏拦截越界副作用
#
#  用法：bash demo/run.sh
# ──────────────────────────────────────────────────────────────
set -uo pipefail
cd "$(dirname "$0")/.."

HENGC=target/debug/hengc
SRC=demo/ledger.heng
OUT=/tmp/heng-demo
OUT_SQLITE=/tmp/heng-demo-sqlite
OUT_ORDERS=/tmp/heng-demo-orders
DB=/tmp/heng-demo.db

hr() { printf '\n══════════════════════════════════════════════════════════════\n%s\n══════════════════════════════════════════════════════════════\n' "$1"; }

echo "0. 构建 hengc（首次较慢）"
cargo build --quiet -p hengc

# ── 1. 静态检查 ────────────────────────────────────────────────
hr "1. 静态检查：hengc check $SRC"
$HENGC check "$SRC" && echo "✓ 零诊断（exit 0）"

# ── 2. requires 分类 ──────────────────────────────────────────
hr "2. 契约前提分类：hengc contract $SRC"
$HENGC contract "$SRC"

# ── 3. 双视图（给人看的架构合同视图）────────────────────────────
hr "3. 架构/契约视图（给人看）：hengc view $SRC"
$HENGC view "$SRC"

# ── 4. 变更影响 ───────────────────────────────────────────────
hr "4. 变更影响分析：改了 Sku 影响谁？"
$HENGC impact Sku "$SRC"

# ── 5. 编译 + 运行（内存后端）──────────────────────────────────
hr "5. 编译成原生二进制并运行：hengc build → heng_app"
rm -rf "$OUT"
$HENGC build --out "$OUT" "$SRC" 2>/dev/null | tail -1
echo "--- 运行 ---"
"$OUT/target/debug/heng_app"

# ── 6. SQLite：跨进程持久化 ─────────────────────────────────────
hr "6. SQLite 后端：换 SQLite 后端，同一进程外跑两次看持久化（demo/counter.heng）"
rm -rf "$OUT_SQLITE" "$DB"
$HENGC build --db sqlite --out "$OUT_SQLITE" demo/counter.heng 2>/dev/null | tail -1
echo "--- 第一次运行（seed=1，+1 → 2）---"
HENG_DB_PATH="$DB" "$OUT_SQLITE/target/debug/heng_app" | tail -2
echo "--- 第二次运行（读到上一进程写的 2，+1 → 3；同一行 version 递增）---"
HENG_DB_PATH="$DB" "$OUT_SQLITE/target/debug/heng_app" | tail -2

# ── 7. 覆盖率：补测前 ──────────────────────────────────────────
hr "7. 契约覆盖率（补测前）：hengc coverage $SRC"
$HENGC coverage "$SRC"

# ── 8. 从契约生成测试并跑 ──────────────────────────────────────
hr "8. 从契约生成测试并运行：hengc spec test --out $OUT $SRC"
$HENGC spec test --out "$OUT" "$SRC" 2>&1 | grep -E "^test result|契约测试通过" 

# ── 9. 覆盖率：补测后闭合 ─────────────────────────────────────
hr "9. 契约覆盖率（补测后闭合）：hengc coverage --tests $OUT/tests $SRC"
$HENGC coverage --tests "$OUT/tests" "$SRC"

# ── 10. 契约护栏：源码里的契约违规在检查期被拦下 ────────────────
hr "10. 契约护栏：两类典型违规在检查期被拦下（exit 1）"
set +e
echo "— 越界副作用：impl 用了 effects 没声明的写操作（E201）"
$HENGC check examples/e201_undeclared_effect.heng
echo "exit=$?（应为 1）"
echo
echo "— after 快照无从合成：ensures 引用了没有写操作支撑的 wallet_after（E405）"
$HENGC check examples/e405_after_snapshot_missing.heng
echo "exit=$?（应为 1）"
set -e

# ── 11. 订单服务：声明式 HTTP 服务 ──────────────────────────────
hr "11. 订单服务：service 块 → HTTP 服务（POST /orders/1/items）"
rm -rf "$OUT_ORDERS"
$HENGC build --project demo/orders/heng.toml --out "$OUT_ORDERS" 2>/dev/null | tail -1
echo "--- 启动服务并请求一次 ---"
if command -v curl >/dev/null 2>&1; then
  HENG_PORT=18123 "$OUT_ORDERS/target/debug/orders" &
  SERVER_PID=$!
  sleep 1
  curl -s -X POST "http://127.0.0.1:18123/orders/1/items" -d '{"sku_id":"1","qty":1}'
  echo
  curl -s "http://127.0.0.1:18123/orders/1"
  echo
  kill "$SERVER_PID" 2>/dev/null || true
  wait "$SERVER_PID" 2>/dev/null || true
else
  echo "（没有 curl，跳过 HTTP 请求；服务已构建：$OUT_ORDERS）"
fi

hr "demo 结束"
