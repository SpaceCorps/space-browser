#include <jni.h>
#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <sys/resource.h>

typedef int32_t (*measure_fn)(void *, const uint8_t *, size_t, uint32_t);
extern size_t sb_android_render(uint32_t, uint32_t, uint32_t, measure_fn, void *, uint8_t *, size_t);
#define MAX_PACKET (1024u * 1024u)
#define MAX_DOCUMENT (512u * 1024u)
#define MAX_CSS_PACKET (4u + 2u * (8u + 64u * 1024u))
#define MAX_PLAN (4u + 2u * (8u + 2048u))
extern size_t sb_android_stylesheet_plan(const uint8_t *, size_t, uint8_t *, size_t);
extern size_t sb_android_render_remote_css(const uint8_t *, size_t, uint32_t, uint32_t, uint32_t, const uint8_t *, size_t, measure_fn, void *, uint8_t *, size_t);
extern size_t sb_android_render_remote(const uint8_t *, size_t, uint32_t, uint32_t, uint32_t, measure_fn, void *, uint8_t *, size_t);
extern size_t sb_android_image_mapping(uint32_t, uint32_t, int32_t, int32_t, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t, double *, size_t);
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

JNIEXPORT jbyteArray JNICALL Java_tech_spacecorps_browser_NativePage_renderRemote(JNIEnv *env, jclass owner, jbyteArray source, jboolean plain, jbyteArray sheets, jint width, jint height) {
    if (source == NULL || sheets == NULL || width < 160 || width > 1600 || height < 64 || height > 1600) return NULL;
    jsize length = (*env)->GetArrayLength(env, source);
    jsize sheet_length = (*env)->GetArrayLength(env, sheets);
    if (sheet_length < 0 || (size_t)sheet_length > MAX_CSS_PACKET || length <= 0 || (size_t)length > MAX_DOCUMENT || (*env)->ExceptionCheck(env)) return NULL;
    jmethodID method = (*env)->GetStaticMethodID(env, owner, "measure", "([BI)I");
    if (method == NULL || (*env)->ExceptionCheck(env)) return NULL;
    uint8_t *input = malloc((size_t)length);
    uint8_t *style = sheet_length > 0 ? malloc((size_t)sheet_length) : NULL;
    uint8_t *buffer = malloc(MAX_PACKET);
    if (input == NULL || buffer == NULL || (sheet_length > 0 && style == NULL)) { free(input); free(style); free(buffer); return NULL; }
    (*env)->GetByteArrayRegion(env, source, 0, length, (jbyte *)input);
    if (sheet_length > 0 && !(*env)->ExceptionCheck(env)) (*env)->GetByteArrayRegion(env, sheets, 0, sheet_length, (jbyte *)style);
    if ((*env)->ExceptionCheck(env)) { free(input); free(style); free(buffer); return NULL; }
    struct measure_context context = { env, owner, method };
    size_t written = sb_android_render_remote_css(input, (size_t)length, plain == JNI_TRUE ? 1u : 0u,
        (uint32_t)width, (uint32_t)height, style, (size_t)sheet_length, measure, &context, buffer, MAX_PACKET);
    free(input); free(style);
    jbyteArray result = NULL;
    if (written > 0 && written <= MAX_PACKET && !(*env)->ExceptionCheck(env)) {
        result = (*env)->NewByteArray(env, (jsize)written);
        if (result != NULL) (*env)->SetByteArrayRegion(env, result, 0, (jsize)written, (const jbyte *)buffer);
    }
    free(buffer);
    return result;
}

JNIEXPORT jbyteArray JNICALL Java_tech_spacecorps_browser_NativePage_stylesheetPlan(JNIEnv *env, jclass owner, jbyteArray source) {
    (void)owner;
    if (source == NULL) return NULL;
    jsize length = (*env)->GetArrayLength(env, source);
    if (length <= 0 || (size_t)length > MAX_DOCUMENT || (*env)->ExceptionCheck(env)) return NULL;
    uint8_t *input = malloc((size_t)length); uint8_t buffer[MAX_PLAN];
    if (input == NULL) return NULL;
    (*env)->GetByteArrayRegion(env, source, 0, length, (jbyte *)input);
    if ((*env)->ExceptionCheck(env)) { free(input); return NULL; }
    size_t written = sb_android_stylesheet_plan(input, (size_t)length, buffer, MAX_PLAN); free(input);
    if (!written || written > MAX_PLAN || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray result = (*env)->NewByteArray(env, (jsize)written);
    if (result != NULL) (*env)->SetByteArrayRegion(env, result, 0, (jsize)written, (const jbyte *)buffer);
    return result;
}

/* Fixed scalar-only mapping of an already retained bitmap; no resource access. */
JNIEXPORT jdoubleArray JNICALL Java_tech_spacecorps_browser_NativePage_mapImage(
    JNIEnv *env, jclass owner, jint sw, jint sh, jint x, jint y, jint width, jint height,
    jint mode, jint px, jint py) {
    (void)owner;
    double edges[8];
    if (sw < 1 || sw > 512 || sh < 1 || sh > 512 || x < -32000 || x > 32000 ||
        y < -32000 || y > 32000 || width < 1 || width > 32000 || height < 1 || height > 32000 ||
        mode < 0 || mode > 2 || px < 0 || px > 1000000 || py < 0 || py > 1000000) return NULL;
    if (sb_android_image_mapping((uint32_t)sw, (uint32_t)sh, (int32_t)x, (int32_t)y,
        (uint32_t)width, (uint32_t)height, (uint32_t)mode, (uint32_t)px, (uint32_t)py, edges, 8) != 8) return NULL;
    jdoubleArray result = (*env)->NewDoubleArray(env, 8);
    if (result != NULL) (*env)->SetDoubleArrayRegion(env, result, 0, 8, edges);
    return result;
}

/* Only the non-exported isolated service declares this JNI method. */
#define MAX_IMAGE_INPUT (256u * 1024u)
#define MAX_IMAGE_OUTPUT (16u + 512u * 512u * 4u)
extern size_t sb_android_isolated_decode(uint32_t, const uint8_t *, size_t, uint8_t *, size_t);
JNIEXPORT jbyteArray JNICALL Java_tech_spacecorps_browser_DecodeService_decodeNative(JNIEnv *env, jclass owner, jint format, jbyteArray encoded) {
    (void)owner;
    if (format < 1 || format > 3 || encoded == NULL) return NULL;
    jsize length = (*env)->GetArrayLength(env, encoded);
    if (length <= 0 || (size_t)length > MAX_IMAGE_INPUT || (*env)->ExceptionCheck(env)) return NULL;
    uint8_t *input = malloc((size_t)length);
    uint8_t *output = malloc(MAX_IMAGE_OUTPUT);
    if (input == NULL || output == NULL) { free(input); free(output); return NULL; }
    (*env)->GetByteArrayRegion(env, encoded, 0, length, (jbyte *)input);
    size_t written = (*env)->ExceptionCheck(env) ? 0 : sb_android_isolated_decode((uint32_t)format, input, (size_t)length, output, MAX_IMAGE_OUTPUT);
    free(input);
    jbyteArray result = NULL;
    if (written >= 20 && written <= MAX_IMAGE_OUTPUT && !(*env)->ExceptionCheck(env)) {
        result = (*env)->NewByteArray(env, (jsize)written);
        if (result != NULL) (*env)->SetByteArrayRegion(env, result, 0, (jsize)written, (const jbyte *)output);
    }
    free(output);
    return result;
}

/* Linux/Android getrusage reports process peak resident set in KiB.
 * Observation only, not a process memory quota. No filesystem access. */
JNIEXPORT jlong JNICALL Java_tech_spacecorps_browser_DecodeService_peakRssKiB(JNIEnv *env, jclass owner) {
    (void)env; (void)owner;
    struct rusage usage;
    if (getrusage(RUSAGE_SELF, &usage) != 0 || usage.ru_maxrss <= 0) return -1;
    return (jlong)usage.ru_maxrss;
}
