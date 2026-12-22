#include <node_api.h>
#include <math.h>
extern uint32_t plan(uint32_t, uint32_t, uint32_t);

static napi_value call(napi_env env, napi_callback_info info) {
    napi_value args[4], result;
    size_t count = 4;
    double v[3];
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count != 3) goto invalid;
    for (int i = 0; i < 3; i++) {
        if (napi_get_value_double(env, args[i], &v[i]) != napi_ok ||
            !isfinite(v[i]) || v[i] < 0 || v[i] > UINT32_MAX || trunc(v[i]) != v[i]) goto invalid;
    }
    if (napi_create_uint32(env, plan(v[0], v[1], v[2]), &result) == napi_ok) return result;
invalid:
    napi_throw_type_error(env, NULL, "expected three uint32 arguments");
    return NULL;
}

NAPI_MODULE_INIT() {
    napi_value fn;
    if (napi_create_function(env, "plan", NAPI_AUTO_LENGTH, call, NULL, &fn) != napi_ok) return NULL;
    return fn;
}
