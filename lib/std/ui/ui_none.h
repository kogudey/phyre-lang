/* Included by ui_sys.c when a program is built for a terminal alone. */
int ui_init(void) { snprintf(ui_err, sizeof ui_err, "this program is built for a terminal only (`screen = terminal`)"); return 0; }
void * ui_window_open(const char *title, int32_t width, int32_t height, int32_t resizable) { (void)title; (void)width; (void)height; (void)resizable; return NULL; }
void ui_window_close(void *w) { (void)w; }
int32_t ui_window_id(void *w) { (void)w; return 0; }
void ui_window_set_title(void *w, const char *title) { (void)w; (void)title; }
void ui_window_show(void *w) { (void)w; }
void ui_window_size(void *w, int32_t *width, int32_t *height) { (void)w; *width = 0; *height = 0; }
void ui_window_set_size(void *w, int32_t width, int32_t height) { (void)w; (void)width; (void)height; }
void ui_window_set_min_size(void *w, int32_t width, int32_t height) { (void)w; (void)width; (void)height; }
int32_t ui_window_is_maximized(void *w) { (void)w; return 0; }
int32_t ui_window_is_unseen(void *w) { (void)w; return 0; }
void ui_window_maximize(void *w) { (void)w; }
void ui_window_room(void *w, int32_t *width, int32_t *height) { (void)w; *width = 0; *height = 0; }
double ui_window_scale(void *w) { (void)w; return 1; }
void ui_window_set_smoothing(void *w, int32_t smoothing) { (void)w; (void)smoothing; }
int32_t ui_frame_begin(void *w, uint32_t background, double x, double y, double width, double height) { (void)w; (void)background; (void)x; (void)y; (void)width; (void)height; return 1; }
void *ui_canvas_open(int32_t pw, int32_t ph, double scale) { (void)pw; (void)ph; (void)scale; return NULL; }
void *ui_canvas_read(void *w) { return w; }
void *ui_canvas_part(void *w, int32_t x, int32_t y, int32_t width, int32_t height) { (void)x; (void)y; (void)width; (void)height; return w; }
void ui_canvas_close(void *w) { (void)w; }
int32_t ui_frame_shift(void *w, double x, double y, double width, double height, double dx, double dy) { (void)w; (void)x; (void)y; (void)width; (void)height; (void)dx; (void)dy; return 0; }
void ui_frame_end(void *w) { (void)w; }
void ui_clip_push(void *w, double x, double y, double width, double height) { (void)w; (void)x; (void)y; (void)width; (void)height; }
void ui_clip_pop(void *w) { (void)w; }
void ui_box(void *w, const ui_box_paint *b) { (void)w; (void)b; }
void ui_line(void *w, double x1, double y1, double x2, double y2, double width, uint32_t color) { (void)w; (void)x1; (void)y1; (void)x2; (void)y2; (void)width; (void)color; }
void ui_shape(void *w, const char *what, double alpha) { (void)w; (void)what; (void)alpha; }
void ui_group_push(void *w, const char *how) { (void)w; (void)how; }
void ui_group_pop(void *w) { (void)w; }
int32_t ui_group_keep(void *w, const char *how, int32_t key) { (void)w; (void)how; (void)key; return 0; }
void ui_letters(void *w, int32_t font, double size, double x, double baseline, const char *text, const char *how, double alpha) { (void)w; (void)font; (void)size; (void)x; (void)baseline; (void)text; (void)how; (void)alpha; }
void ui_picture_in(void *w, const void *px, int32_t pw, int32_t ph, double x, double y, double width, double height, double alpha, int32_t nearest) { (void)w; (void)px; (void)pw; (void)ph; (void)x; (void)y; (void)width; (void)height; (void)alpha; (void)nearest; }
double ui_zoom(void *w) { (void)w; return 1; }
int32_t ui_save_bmp(void *w, const char *path) { (void)w; (void)path; return 0; }
int32_t ui_font_with(int32_t font, const char *features) { (void)features; return font; }
int32_t ui_font_ranged(int32_t font, const char *ranges) { (void)ranges; return font; }
int32_t ui_font_chain(int32_t font, const char *then) { (void)then; return font; }
int32_t ui_font_vary(int32_t font, const char *where) { (void)where; return font; }
double ui_ink_below(int32_t font, double size, const char *text) { (void)font; (void)size; (void)text; return 0; }
int32_t ui_font_painted(int32_t font, const char *how) { (void)how; return font; }
int32_t ui_font_measured(int32_t font, const char *how) { (void)how; return font; }
const char *ui_font_axes(int32_t font) { (void)font; return ""; }
const char *ui_font_names(const char *start) { (void)start; return ""; }
void ui_font_forget(const char *start) { (void)start; }
int32_t ui_font_told(int32_t font) { (void)font; return 0; }
void ui_font_last(int32_t font) { (void)font; }
int32_t ui_font_covers(int32_t font, uint32_t cp) { (void)font; (void)cp; return 0; }
int32_t ui_font_has(int32_t font, const char *tag) { (void)font; (void)tag; return 0; }
int32_t ui_font_load(const char *path) { (void)path; return -1; }
int32_t ui_font_name(const char *key, int32_t font) { (void)key; (void)font; return 0; }
int32_t ui_font_named(const char *key) { (void)key; return -1; }
int32_t ui_font_about(const char *path) { (void)path; return 0; }
const char * ui_font_family(void) { return ""; }
void ui_set_text_scale(double scale) { (void)scale; }
double ui_font_length(int32_t font, double size, int32_t which) { (void)font; (void)size; (void)which; return 0; }
void ui_font_metrics(int32_t font, double size, double *ascent, double *descent, double *gap) { (void)font; (void)size; *ascent = 0; *descent = 0; *gap = 0; }
int32_t ui_ink_gaps(int32_t font, double size, const char *text, double y0, double y1) { (void)font; (void)size; (void)text; (void)y0; (void)y1; return 0; }
double ui_ink_gap(int32_t i) { (void)i; return 0; }
double ui_text_width(int32_t font, double size, const char *text) { (void)font; (void)size; (void)text; return 0; }
double ui_text_prefix(int32_t font, double size, const char *text, int32_t chars) { (void)font; (void)size; (void)text; (void)chars; return 0; }
int32_t ui_text_hit(int32_t font, double size, const char *text, double x) { (void)font; (void)size; (void)text; (void)x; return 0; }
void ui_text(void *w, int32_t font, double size, double x, double baseline, const char *text, uint32_t color) { (void)w; (void)font; (void)size; (void)x; (void)baseline; (void)text; (void)color; }
void ui_picture(void *w, const void *px, int32_t width, int32_t height, int32_t x, int32_t y, double alpha) { (void)w; (void)px; (void)width; (void)height; (void)x; (void)y; (void)alpha; }
void ui_icon_clear(void) {  }
void ui_icon_add(const void *px, int32_t w, int32_t h) { (void)px; (void)w; (void)h; }
int32_t ui_window_set_icon(void *w) { (void)w; return 0; }
void ui_file_dialog(void *w, int32_t mode, int32_t code, const char *filters, const char *start, int32_t many) { (void)w; (void)mode; (void)code; (void)filters; (void)start; (void)many; }
void ui_set_cursor_picture(int32_t id, const void *px, int32_t w, int32_t h, int32_t x, int32_t y) { (void)id; (void)px; (void)w; (void)h; (void)x; (void)y; }
