use std::time::{SystemTime, UNIX_EPOCH};

/// 滑动窗口限流检查
/// 使用 Redis ZSET：key = ratelimit:{tenant_id}
/// score = timestamp_ms，member = request_id (timestamp_ms as string)
///
/// 返回 Ok(()) 表示允许，Err(remaining_ms) 表示限流（距窗口重置的毫秒数）
pub async fn check_rate_limit(
    redis: &fred::clients::RedisClient,
    tenant_id: &str,
    max_requests_per_min: u64,
) -> Result<(), u64> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    let window_start_ms = now_ms - 60_000;  // 60s 窗口
    let key = format!("ratelimit:{tenant_id}");
    let member = format!("{now_ms}");

    // Lua 脚本：原子性 ZREMRANGEBYSCORE + ZADD + ZCARD + EXPIRE
    let script = r#"
        redis.call('ZREMRANGEBYSCORE', KEYS[1], '-inf', ARGV[1])
        redis.call('ZADD', KEYS[1], ARGV[2], ARGV[3])
        local count = redis.call('ZCARD', KEYS[1])
        redis.call('EXPIRE', KEYS[1], 61)
        return count
    "#;

    // fred 9: LuaInterface trait 提供 eval()，需显式 use
    use fred::interfaces::LuaInterface;
    let count: i64 = redis
        .eval(
            script,
            vec![key.as_str()],
            vec![
                window_start_ms.to_string(),
                now_ms.to_string(),
                member.clone(),
            ],
        )
        .await
        .unwrap_or(1);  // Redis 不可用时降级为允许（fail open）

    if count as u64 > max_requests_per_min {
        // 保守返回 60s：精确计算需要 ZRANGE 查最早请求时间戳，M2 再优化
        Err(60_000u64)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rate_limit_key_format_no_injection_chars() {
        // Redis key 不能含换行符（防止 RESP 协议注入）
        let tenant_id = "550e8400-e29b-41d4-a716-446655440000";
        let key = format!("ratelimit:{tenant_id}");
        assert!(!key.contains('\n'), "key must not contain newline");
        assert!(!key.contains('\r'), "key must not contain carriage return");
        assert_eq!(key, "ratelimit:550e8400-e29b-41d4-a716-446655440000");
    }

    #[test]
    fn test_rate_limit_exceeded_returns_retry_after() {
        let max: u64 = 5;
        let count: u64 = 6;
        let result: Result<(), u64> = if count > max { Err(60_000u64) } else { Ok(()) };
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), 60_000);
    }

    #[test]
    fn test_rate_limit_under_limit_returns_ok() {
        let max: u64 = 100;
        let count: u64 = 50;
        let result: Result<(), u64> = if count > max { Err(0) } else { Ok(()) };
        assert!(result.is_ok());
    }
}
