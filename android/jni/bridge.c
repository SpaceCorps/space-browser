#include <jni.h>
#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>

typedef int32_t (*measure_fn)(void *, const uint8_t *, size_t, uint32_t);
extern size_t sb_android_render(uint32_t, uint32_t, uint32_t, measure_fn, void *, uint8_t *, size_t);
#define MAX_PACKET (256u * 1024u)
struct measure_context { JNIEnv *env; jclass owner; jmethodID method; };
static int32_t measure(void *opaque, const uint8_t *text, size_t length, uint32_t size) {
    struct measure_context *ctx = opaque;
    JNIEnv *env = ctx->env;
    if ((*env)->ExceptionCheck(env) || length > 4096 || size > 512) return -1;
    jbyteArray bytes = (*env)->NewByteArray(env, (jsize)length);
    if (bytes == NULL) return -1;
    (*env)->SetByteArrayRegion(env, bytes, 0, (jsize)length, (const jbyte *)text);
    if ((*env)->ExceptionCheck(env)) { (*env)->DeleteLocalRef(env, bytes); return -1; }
    jint result = (*env)->CallStaticIntMethod(env, ctx->owner, ctx->method, bytes, (jint)size);
    (*env)->DeleteLocalRef(env, bytes);
    return (*env)->ExceptionCheck(env) ? -1 : result;
}
JNIEXPORT jbyteArray JNICALL Java_tech_spacecorps_browser_NativePage_render(JNIEnv *env, jclass owner, jint page, jint width, jint height) {
    if (page < 1 || page > 3 || width < 160 || width > 1600 || height < 64 || height > 1600) return NULL;
    jmethodID method = (*env)->GetStaticMethodID(env, owner, "measure", "([BI)I");
    if (method == NULL || (*env)->ExceptionCheck(env)) return NULL;
    uint8_t *buffer = malloc(MAX_PACKET);
    if (buffer == NULL) return NULL;
    struct measure_context context = { env, owner, method };
    size_t written = sb_android_render((uint32_t)page, (uint32_t)width, (uint32_t)height, measure, &context, buffer, MAX_PACKET);
    jbyteArray result = NULL;
    if (written > 0 && written <= MAX_PACKET && !(*env)->ExceptionCheck(env)) {
        result = (*env)->NewByteArray(env, (jsize)written);
        if (result != NULL) (*env)->SetByteArrayRegion(env, result, 0, (jsize)written, (const jbyte *)buffer);
    }
    free(buffer);
    return result;
}
