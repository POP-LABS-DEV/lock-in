/*
 * lockin-overlay — GTK4 + gtk4-layer-shell 100% opaque fullscreen block cover.
 *
 * Reads one JSON object per line on stdin:
 *   {
 *     "action": "show",
 *     "headline": "...",
 *     "detail": "...",
 *     "countdown_seconds": 15,
 *     "allow_ask_buddy": true,
 *     "dismiss": false,
 *     "target": "Discord",
 *     "rule_title": "Evening Focus",
 *     "flow_id": "evening-social",
 *     "cause": "Window Blocked",
 *     "tone": "accent",        // "accent" | "info" | "danger"
 *     "cover_line": "...",
 *     "show_clock": true,
 *     "window_address": "0x55a1..."
 *   }
 *   {"action": "hide"}
 *
 * Canvas is 100% opaque (#111214) so zero pixels from blocked windows leak through.
 * The window stays hidden until the first show, and a later show updates labels in
 * place so the cover does not steal focus or flicker every second.
 */
#include <ctype.h>
#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <glib-unix.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef struct {
    GtkWindow *window;
    GtkWidget *root_box;
    GtkLabel *clock_label;
    GtkLabel *top_pill_label;
    GtkImage *emblem_icon;
    GtkLabel *target_chip;
    GtkLabel *cause_pill;
    GtkLabel *headline;
    GtkLabel *detail;
    GtkWidget *countdown_box;
    GtkLabel *countdown_label;
    GtkProgressBar *countdown_bar;
    GtkWidget *note_box;
    GtkLabel *note_label;
    GtkWidget *close_btn;
    GtkWidget *ask_btn;
    GtkWidget *switch_btn;
    GtkWidget *dismiss_btn;
    GtkRevealer *details_revealer;
    GtkLabel *details_label;
    gboolean mapped;
    gboolean night;
    gint64 night_open_until;
    int remaining;
    int total_seconds;
    guint timer;
    guint clock_timer;
    char *window_address;
    GString *line;
} OverlayUi;

static gboolean is_safe_window_address(const char *addr) {
    if (addr == NULL || addr[0] == '\0') {
        return FALSE;
    }
    const char *rest = addr;
    if (rest[0] == '0' && (rest[1] == 'x' || rest[1] == 'X')) {
        rest += 2;
    }
    size_t len = strlen(rest);
    if (len == 0 || len > 20) {
        return FALSE;
    }
    for (size_t i = 0; i < len; i++) {
        if (!isxdigit((unsigned char)rest[i])) {
            return FALSE;
        }
    }
    return TRUE;
}

static void spawn_detached(const char *const *argv) {
    g_spawn_async(NULL, (char **)argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL, NULL);
}

static void on_ask_buddy(GtkButton *btn, gpointer user_data) {
    (void)btn;
    (void)user_data;
    const char *argv[] = {"lockin", "--route=/buddy/ask", NULL};
    spawn_detached(argv);
}

static void on_open_lockin(GtkButton *btn, gpointer user_data) {
    (void)btn;
    OverlayUi *ui = user_data;
    const char *argv[] = {"lockin", ui->night ? "--route=/rules/night" : NULL, NULL};
    if (ui->night) {
        ui->night_open_until = g_get_monotonic_time() + 2 * G_TIME_SPAN_SECOND;
        gtk_widget_set_visible(GTK_WIDGET(ui->window), FALSE);
        ui->mapped = FALSE;
    }
    spawn_detached(argv);
}

static void on_switch_workspace(GtkButton *btn, gpointer user_data) {
    (void)btn;
    (void)user_data;
    const char *argv[] = {
        "hyprctl",
        "eval",
        "hl.dispatch(hl.dsp.focus({ workspace = 'empty' }))",
        NULL};
    spawn_detached(argv);
}

static void on_close_window_clicked(GtkButton *btn, gpointer user_data) {
    (void)btn;
    OverlayUi *ui = user_data;
    if (!ui->night && is_safe_window_address(ui->window_address)) {
        char lua[256];
        g_snprintf(
            lua,
            sizeof lua,
            "local w = hl.get_window('address:%s'); "
            "if w then hl.dispatch(hl.dsp.window.close({ window = 'address:%s' })) end",
            ui->window_address,
            ui->window_address);
        const char *argv[] = {"hyprctl", "eval", lua, NULL};
        spawn_detached(argv);
    } else {
        const char *argv[] = {
            "hyprctl",
            "eval",
            "hl.dispatch(hl.dsp.focus({ workspace = 'empty' }))",
            NULL};
        spawn_detached(argv);
    }
}

static void on_dismiss_clicked(GtkButton *btn, gpointer user_data) {
    (void)btn;
    OverlayUi *ui = user_data;
    gtk_widget_set_visible(GTK_WIDGET(ui->window), FALSE);
    ui->mapped = FALSE;
}

static void on_toggle_details(GtkButton *btn, gpointer user_data) {
    (void)btn;
    OverlayUi *ui = user_data;
    gboolean shown = gtk_revealer_get_reveal_child(ui->details_revealer);
    gtk_revealer_set_reveal_child(ui->details_revealer, !shown);
}

static void update_clock(OverlayUi *ui) {
    time_t now = time(NULL);
    struct tm local_tm;
    if (localtime_r(&now, &local_tm) == NULL) {
        return;
    }
    char buf[32];
    if (strftime(buf, sizeof buf, "%-I:%M %p", &local_tm) == 0) {
        strftime(buf, sizeof buf, "%H:%M", &local_tm);
    }
    gtk_label_set_text(ui->clock_label, buf);
}

static gboolean on_clock_tick(gpointer user_data) {
    OverlayUi *ui = user_data;
    if (ui->mapped) {
        update_clock(ui);
    }
    return G_SOURCE_CONTINUE;
}

static void apply_css(void) {
    GtkCssProvider *provider = gtk_css_provider_new();
    const char *css =
        /* 100% opaque obsidian canvas — zero transparency, zero window bleed */
        "window.lockin-cover {"
        "  background-color: #111214;"
        "  background-image: radial-gradient(ellipse at 50% 0%, rgba(232, 196, 162, 0.085), rgba(17, 18, 20, 0) 64%);"
        "  color: #f2eee8;"
        "}"
        "window.lockin-cover.tone-info {"
        "  background-image: radial-gradient(ellipse at 50% 0%, rgba(174, 191, 214, 0.095), rgba(17, 18, 20, 0) 64%);"
        "}"
        "window.lockin-cover.tone-danger {"
        "  background-image: radial-gradient(ellipse at 50% 0%, rgba(229, 161, 151, 0.095), rgba(17, 18, 20, 0) 64%);"
        "}"
        ".top-bar { padding: 20px 28px; }"
        ".brand-badge {"
        "  background-color: #1a1b1e;"
        "  border: 1px solid #2a2c30;"
        "  border-radius: 7px;"
        "  padding: 4px;"
        "  color: #e8c4a2;"
        "}"
        ".brand-text {"
        "  font-size: 11px;"
        "  font-weight: 700;"
        "  letter-spacing: 2.2px;"
        "  color: #6f6b66;"
        "}"
        ".clock-text {"
        "  font-size: 13px;"
        "  font-weight: 600;"
        "  color: #a29d96;"
        "  font-variant-numeric: tabular-nums;"
        "}"
        ".top-pill {"
        "  background-color: #1a1b1e;"
        "  border: 1px solid #2a2c30;"
        "  border-radius: 999px;"
        "  padding: 5px 12px;"
        "  font-size: 12px;"
        "  font-weight: 600;"
        "  color: #e8c4a2;"
        "}"
        ".tone-info .top-pill { color: #aebfd6; }"
        ".tone-danger .top-pill { color: #e5a197; }"
        ".card {"
        "  background-color: #1a1b1e;"
        "  border: 1px solid #2a2c30;"
        "  border-radius: 22px;"
        "  padding: 30px 28px 22px;"
        "  box-shadow: 0 24px 64px rgba(0, 0, 0, 0.55);"
        "}"
        ".emblem-outer {"
        "  background-color: rgba(232, 196, 162, 0.07);"
        "  border: 1px solid rgba(232, 196, 162, 0.25);"
        "  border-radius: 999px;"
        "  min-width: 68px;"
        "  min-height: 68px;"
        "}"
        ".tone-info .emblem-outer {"
        "  background-color: rgba(174, 191, 214, 0.07);"
        "  border-color: rgba(174, 191, 214, 0.28);"
        "}"
        ".tone-danger .emblem-outer {"
        "  background-color: rgba(229, 161, 151, 0.07);"
        "  border-color: rgba(229, 161, 151, 0.28);"
        "}"
        ".emblem-inner {"
        "  background-color: rgba(232, 196, 162, 0.15);"
        "  border-radius: 999px;"
        "  min-width: 46px;"
        "  min-height: 46px;"
        "  color: #e8c4a2;"
        "}"
        ".tone-info .emblem-inner {"
        "  background-color: rgba(174, 191, 214, 0.15);"
        "  color: #aebfd6;"
        "}"
        ".tone-danger .emblem-inner {"
        "  background-color: rgba(229, 161, 151, 0.15);"
        "  color: #e5a197;"
        "}"
        ".target-chip {"
        "  background-color: #141518;"
        "  border: 1px solid #2a2c30;"
        "  border-radius: 999px;"
        "  padding: 4px 11px;"
        "  font-family: monospace;"
        "  font-size: 11.5px;"
        "  color: #f2eee8;"
        "}"
        ".cause-pill {"
        "  background-color: rgba(232, 196, 162, 0.14);"
        "  border: 1px solid rgba(232, 196, 162, 0.28);"
        "  border-radius: 999px;"
        "  padding: 4px 11px;"
        "  font-size: 11.5px;"
        "  font-weight: 600;"
        "  color: #e8c4a2;"
        "}"
        ".tone-info .cause-pill {"
        "  background-color: rgba(174, 191, 214, 0.14);"
        "  border-color: rgba(174, 191, 214, 0.28);"
        "  color: #aebfd6;"
        "}"
        ".tone-danger .cause-pill {"
        "  background-color: rgba(229, 161, 151, 0.14);"
        "  border-color: rgba(229, 161, 151, 0.28);"
        "  color: #e5a197;"
        "}"
        ".headline {"
        "  font-size: 24px;"
        "  font-weight: 700;"
        "  color: #f2eee8;"
        "}"
        ".detail {"
        "  font-size: 14.5px;"
        "  color: #a29d96;"
        "}"
        ".inset-box {"
        "  background-color: #141518;"
        "  border: 1px solid #2a2c30;"
        "  border-radius: 14px;"
        "  padding: 14px 16px;"
        "}"
        ".countdown {"
        "  font-family: monospace;"
        "  font-size: 38px;"
        "  font-weight: 700;"
        "  color: #f2eee8;"
        "  font-variant-numeric: tabular-nums;"
        "}"
        ".countdown-caption {"
        "  font-size: 12px;"
        "  color: #a29d96;"
        "}"
        "progressbar.lockin-meter trough {"
        "  min-height: 6px;"
        "  border-radius: 999px;"
        "  background-color: #25272b;"
        "}"
        "progressbar.lockin-meter progress {"
        "  min-height: 6px;"
        "  border-radius: 999px;"
        "  background-color: #e8c4a2;"
        "}"
        ".tone-info progressbar.lockin-meter progress { background-color: #aebfd6; }"
        ".tone-danger progressbar.lockin-meter progress { background-color: #e5a197; }"
        ".note-box {"
        "  background-color: #141518;"
        "  border: 1px solid #2a2c30;"
        "  border-left: 3px solid #e8c4a2;"
        "  border-radius: 14px;"
        "  padding: 12px 15px;"
        "}"
        ".tone-info .note-box { border-left-color: #aebfd6; }"
        ".tone-danger .note-box { border-left-color: #e5a197; }"
        ".note-caption {"
        "  font-size: 10px;"
        "  font-weight: 700;"
        "  letter-spacing: 1.1px;"
        "  color: #6f6b66;"
        "}"
        ".note-body {"
        "  font-size: 13.5px;"
        "  color: #f2eee8;"
        "}"
        "button.primary {"
        "  background-image: none;"
        "  background-color: #e8c4a2;"
        "  color: #2b1f15;"
        "  border: none;"
        "  border-radius: 14px;"
        "  min-height: 46px;"
        "  padding: 10px 18px;"
        "  font-size: 15px;"
        "  font-weight: 700;"
        "}"
        "button.primary:hover { background-color: #efd0b3; }"
        "button.primary:active { background-color: #dcb590; }"
        "button.secondary {"
        "  background-image: none;"
        "  background-color: #25272b;"
        "  color: #f2eee8;"
        "  border: 1px solid #383b42;"
        "  border-radius: 14px;"
        "  min-height: 44px;"
        "  padding: 9px 14px;"
        "  font-size: 13.5px;"
        "  font-weight: 600;"
        "}"
        "button.secondary:hover { background-color: #2d3036; border-color: #464a54; }"
        ".footer-sep {"
        "  background-color: #2a2c30;"
        "  min-height: 1px;"
        "}"
        "button.quiet {"
        "  background-image: none;"
        "  background-color: transparent;"
        "  border: none;"
        "  color: #a29d96;"
        "  font-size: 12.5px;"
        "  font-weight: 500;"
        "  padding: 4px 6px;"
        "}"
        "button.quiet:hover { color: #f2eee8; }"
        ".details-box {"
        "  background-color: #141518;"
        "  border: 1px solid #2a2c30;"
        "  border-radius: 10px;"
        "  padding: 10px 12px;"
        "  font-family: monospace;"
        "  font-size: 11.5px;"
        "  color: #6f6b66;"
        "}"
        ".whisper {"
        "  font-size: 12px;"
        "  color: #6f6b66;"
        "}";
    gtk_css_provider_load_from_string(provider, css);
    gtk_style_context_add_provider_for_display(
        gdk_display_get_default(),
        GTK_STYLE_PROVIDER(provider),
        GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
    g_object_unref(provider);
}

static void set_countdown_text(OverlayUi *ui) {
    if (ui->remaining <= 0) {
        gtk_widget_set_visible(ui->countdown_box, FALSE);
        return;
    }
    gtk_widget_set_visible(ui->countdown_box, TRUE);
    int minutes = ui->remaining / 60;
    int seconds = ui->remaining % 60;
    char text[32];
    g_snprintf(text, sizeof text, "%d:%02d", minutes, seconds);
    gtk_label_set_text(ui->countdown_label, text);

    double fraction = 0.0;
    if (ui->total_seconds > 0) {
        double elapsed = (double)(ui->total_seconds - ui->remaining);
        fraction = elapsed / (double)ui->total_seconds;
        if (fraction < 0.0) fraction = 0.0;
        if (fraction > 1.0) fraction = 1.0;
    }
    gtk_progress_bar_set_fraction(ui->countdown_bar, fraction);
}

static gboolean on_tick(gpointer user_data) {
    OverlayUi *ui = user_data;
    if (ui->remaining > 0) {
        ui->remaining -= 1;
    }
    set_countdown_text(ui);
    if (ui->remaining <= 0) {
        ui->timer = 0;
        return G_SOURCE_REMOVE;
    }
    return G_SOURCE_CONTINUE;
}

static void stop_timer(OverlayUi *ui) {
    if (ui->timer != 0) {
        g_source_remove(ui->timer);
        ui->timer = 0;
    }
}

static const char *find_field(const char *json, const char *key) {
    size_t key_len = strlen(key);
    int in_string = 0;
    int escape = 0;
    for (const char *cursor = json; *cursor != '\0'; cursor++) {
        if (in_string) {
            if (escape) {
                escape = 0;
                continue;
            }
            if (*cursor == '\\') {
                escape = 1;
                continue;
            }
            if (*cursor == '"') {
                in_string = 0;
            }
            continue;
        }
        if (*cursor != '"') {
            continue;
        }
        if (strncmp(cursor + 1, key, key_len) == 0 && cursor[1 + key_len] == '"') {
            const char *value = cursor + 2 + key_len;
            while (*value == ' ' || *value == '\t') {
                value++;
            }
            if (*value == ':') {
                return value + 1;
            }
        }
        in_string = 1;
    }
    return NULL;
}

static char *json_string(const char *json, const char *key) {
    const char *value = find_field(json, key);
    if (value == NULL) {
        return g_strdup("");
    }
    while (*value == ' ' || *value == '\t') {
        value++;
    }
    if (*value != '"') {
        return g_strdup("");
    }
    value++;
    GString *out = g_string_new("");
    int escape = 0;
    for (; *value != '\0'; value++) {
        if (escape) {
            char decoded = *value;
            if (*value == 'n') {
                decoded = '\n';
            } else if (*value == 't') {
                decoded = '\t';
            }
            g_string_append_c(out, decoded);
            escape = 0;
            continue;
        }
        if (*value == '\\') {
            escape = 1;
            continue;
        }
        if (*value == '"') {
            break;
        }
        g_string_append_c(out, *value);
    }
    return g_string_free(out, FALSE);
}

static long json_long(const char *json, const char *key, long fallback) {
    const char *value = find_field(json, key);
    if (value == NULL) {
        return fallback;
    }
    while (*value == ' ' || *value == '\t') {
        value++;
    }
    if (*value == '"') {
        value++;
    }
    char *end = NULL;
    long parsed = strtol(value, &end, 10);
    if (end == value) {
        return fallback;
    }
    return parsed;
}

static int json_bool(const char *json, const char *key, int fallback) {
    const char *value = find_field(json, key);
    if (value == NULL) {
        return fallback;
    }
    while (*value == ' ' || *value == '\t') {
        value++;
    }
    if (strncmp(value, "true", 4) == 0) {
        return 1;
    }
    if (strncmp(value, "false", 5) == 0) {
        return 0;
    }
    return fallback;
}

static void apply_tone_class(OverlayUi *ui, const char *tone) {
    GtkWidget *win = GTK_WIDGET(ui->window);
    gtk_widget_remove_css_class(win, "tone-info");
    gtk_widget_remove_css_class(win, "tone-danger");
    if (strcmp(tone, "info") == 0) {
        gtk_widget_add_css_class(win, "tone-info");
        gtk_image_set_from_icon_name(ui->emblem_icon, "alarm-symbolic");
    } else if (strcmp(tone, "danger") == 0) {
        gtk_widget_add_css_class(win, "tone-danger");
        gtk_image_set_from_icon_name(ui->emblem_icon, "security-high-symbolic");
    } else {
        gtk_image_set_from_icon_name(ui->emblem_icon, "changes-prevent-symbolic");
    }
}

static void hide_cover(OverlayUi *ui) {
    stop_timer(ui);
    ui->remaining = 0;
    ui->total_seconds = 0;
    gtk_widget_set_visible(ui->countdown_box, FALSE);
    gtk_revealer_set_reveal_child(ui->details_revealer, FALSE);
    if (ui->window != NULL) {
        gtk_widget_set_visible(GTK_WIDGET(ui->window), FALSE);
    }
    ui->mapped = FALSE;
}

static void show_cover(OverlayUi *ui, const char *json) {
    char *headline = json_string(json, "headline");
    char *detail = json_string(json, "detail");
    char *target = json_string(json, "target");
    char *rule_title = json_string(json, "rule_title");
    char *flow_id = json_string(json, "flow_id");
    char *cause = json_string(json, "cause");
    char *tone = json_string(json, "tone");
    char *cover_line = json_string(json, "cover_line");
    char *win_addr = json_string(json, "window_address");

    long seconds = json_long(json, "countdown_seconds", 0);
    if (seconds < 0) seconds = 0;
    if (seconds > 3600) seconds = 3600;

    int ask = json_bool(json, "allow_ask_buddy", 1);
    int dismiss = json_bool(json, "dismiss", 0);
    int show_clock = json_bool(json, "show_clock", 1);

    if (tone[0] == '\0') {
        g_free(tone);
        tone = g_strdup(seconds > 0 ? "info" : "accent");
    }
    apply_tone_class(ui, tone);

    const char *cause_text =
        cause[0] != '\0' ? cause : (seconds > 0 ? "Pause" : "Blocked");
    const char *pill_text = rule_title[0] != '\0' ? rule_title : cause_text;
    char top_pill_buf[128];
    g_snprintf(top_pill_buf, sizeof top_pill_buf, "\xE2\x80\xA2  %s", pill_text);
    gtk_label_set_text(ui->top_pill_label, top_pill_buf);
    gtk_label_set_text(ui->cause_pill, cause_text);

    gtk_widget_set_visible(GTK_WIDGET(ui->clock_label), show_clock ? TRUE : FALSE);
    update_clock(ui);

    if (target[0] != '\0') {
        gtk_label_set_text(ui->target_chip, target);
        gtk_widget_set_visible(GTK_WIDGET(ui->target_chip), TRUE);
    } else {
        gtk_widget_set_visible(GTK_WIDGET(ui->target_chip), FALSE);
    }

    gtk_label_set_text(ui->headline, headline[0] == '\0' ? "This window is blocked." : headline);
    gtk_label_set_text(ui->detail, detail);
    gtk_widget_set_visible(GTK_WIDGET(ui->detail), detail[0] != '\0');

    if (cover_line[0] != '\0') {
        gtk_label_set_text(ui->note_label, cover_line);
        gtk_widget_set_visible(ui->note_box, TRUE);
    } else {
        gtk_widget_set_visible(ui->note_box, FALSE);
    }

    g_free(ui->window_address);
    ui->window_address = g_strdup(win_addr);
    ui->night = g_strcmp0(cause_text, "Night Contract") == 0;
    gboolean has_addr = is_safe_window_address(ui->window_address);
    gtk_button_set_label(
        GTK_BUTTON(ui->close_btn),
        ui->night ? "Go Back" : has_addr ? "Close Window" : "Switch Workspace");
    gtk_widget_set_visible(ui->switch_btn, has_addr && !ui->night);
    gtk_widget_set_visible(ui->ask_btn, ask ? TRUE : FALSE);
    gtk_widget_set_visible(ui->dismiss_btn, dismiss ? TRUE : FALSE);

    GString *details = g_string_new("");
    if (rule_title[0] != '\0' && flow_id[0] != '\0') {
        g_string_append_printf(details, "Rule:    %s (%s)\n", rule_title, flow_id);
    } else if (rule_title[0] != '\0' || flow_id[0] != '\0') {
        g_string_append_printf(details, "Rule:    %s\n", rule_title[0] != '\0' ? rule_title : flow_id);
    }
    g_string_append(details, "This window is hidden while it's blocked.");
    if (target[0] != '\0') {
        g_string_append_printf(details, "\nTarget:  %s", target);
    }
    gtk_label_set_text(ui->details_label, details->str);
    g_string_free(details, TRUE);

    int next = (int)seconds;
    if (next == 0) {
        stop_timer(ui);
        ui->remaining = 0;
        ui->total_seconds = 0;
        set_countdown_text(ui);
    } else if (ui->timer == 0 || next > ui->remaining + 2 || next + 2 < ui->remaining) {
        if (next > ui->total_seconds) {
            ui->total_seconds = next;
        }
        ui->remaining = next;
        stop_timer(ui);
        set_countdown_text(ui);
        ui->timer = g_timeout_add_seconds(1, on_tick, ui);
    }

    g_free(headline);
    g_free(detail);
    g_free(target);
    g_free(rule_title);
    g_free(flow_id);
    g_free(cause);
    g_free(tone);
    g_free(cover_line);
    g_free(win_addr);

    if (!ui->mapped && (!ui->night || g_get_monotonic_time() >= ui->night_open_until)) {
        gtk_window_present(ui->window);
        ui->mapped = TRUE;
    }
}

static void handle_line(OverlayUi *ui, const char *json) {
    char *action = json_string(json, "action");
    if (strcmp(action, "hide") == 0) {
        hide_cover(ui);
    } else if (strcmp(action, "show") == 0) {
        show_cover(ui, json);
    }
    g_free(action);
}

static gboolean on_stdin(gint fd, GIOCondition condition, gpointer user_data) {
    OverlayUi *ui = user_data;
    if (condition & (G_IO_HUP | G_IO_ERR | G_IO_NVAL)) {
        char leftover[256];
        gssize got = read(fd, leftover, sizeof leftover);
        if (got > 0) {
            g_string_append_len(ui->line, leftover, (gssize)got);
        }
        if (ui->line->len > 0) {
            handle_line(ui, ui->line->str);
            g_string_truncate(ui->line, 0);
        }
        g_application_quit(g_application_get_default());
        return G_SOURCE_REMOVE;
    }
    char buffer[1024];
    for (;;) {
        gssize got = read(fd, buffer, sizeof buffer);
        if (got < 0) {
            break;
        }
        if (got == 0) {
            g_application_quit(g_application_get_default());
            return G_SOURCE_REMOVE;
        }
        for (gssize index = 0; index < got; index++) {
            if (buffer[index] == '\n') {
                handle_line(ui, ui->line->str);
                g_string_truncate(ui->line, 0);
            } else if (ui->line->len < 8192) {
                g_string_append_c(ui->line, buffer[index]);
            }
        }
    }
    return G_SOURCE_CONTINUE;
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    OverlayUi *ui = user_data;
    apply_css();

    GtkWidget *win = gtk_application_window_new(app);
    ui->window = GTK_WINDOW(win);
    gtk_widget_add_css_class(win, "lockin-cover");
    gtk_window_set_title(ui->window, "Lock-In");
    gtk_widget_set_visible(win, FALSE);

    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(ui->window);
        gtk_layer_set_layer(ui->window, GTK_LAYER_SHELL_LAYER_OVERLAY);
        gtk_layer_set_keyboard_mode(ui->window, GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE);
        gtk_layer_set_anchor(ui->window, GTK_LAYER_SHELL_EDGE_TOP, TRUE);
        gtk_layer_set_anchor(ui->window, GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_anchor(ui->window, GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
        gtk_layer_set_anchor(ui->window, GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
        gtk_layer_set_exclusive_zone(ui->window, -1);
    }

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    ui->root_box = root;

    /* Top Ambient Bar */
    GtkWidget *top_bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    gtk_widget_add_css_class(top_bar, "top-bar");

    GtkWidget *brand_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 9);
    gtk_widget_set_hexpand(brand_box, TRUE);
    gtk_widget_set_valign(brand_box, GTK_ALIGN_CENTER);

    GtkWidget *brand_badge = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(brand_badge, "brand-badge");
    GtkWidget *brand_ico = gtk_image_new_from_icon_name("changes-prevent-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(brand_ico), 13);
    gtk_box_append(GTK_BOX(brand_badge), brand_ico);

    GtkWidget *brand_lbl = gtk_label_new("LOCK-IN");
    gtk_widget_add_css_class(brand_lbl, "brand-text");

    gtk_box_append(GTK_BOX(brand_box), brand_badge);
    gtk_box_append(GTK_BOX(brand_box), brand_lbl);

    GtkWidget *clock_lbl = gtk_label_new("");
    gtk_widget_add_css_class(clock_lbl, "clock-text");
    ui->clock_label = GTK_LABEL(clock_lbl);

    GtkWidget *top_pill = gtk_label_new("\xE2\x80\xA2  Active Rule");
    gtk_widget_add_css_class(top_pill, "top-pill");
    ui->top_pill_label = GTK_LABEL(top_pill);

    gtk_box_append(GTK_BOX(top_bar), brand_box);
    gtk_box_append(GTK_BOX(top_bar), clock_lbl);
    gtk_box_append(GTK_BOX(top_bar), top_pill);

    /* Center stage */
    GtkWidget *center = gtk_box_new(GTK_ORIENTATION_VERTICAL, 14);
    gtk_widget_set_vexpand(center, TRUE);
    gtk_widget_set_halign(center, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(center, GTK_ALIGN_CENTER);

    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 14);
    gtk_widget_add_css_class(card, "card");
    gtk_widget_set_size_request(card, 468, -1);

    /* Concentric emblem */
    GtkWidget *emblem_outer = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(emblem_outer, "emblem-outer");
    gtk_widget_set_halign(emblem_outer, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(emblem_outer, GTK_ALIGN_CENTER);

    GtkWidget *emblem_inner = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_add_css_class(emblem_inner, "emblem-inner");
    gtk_widget_set_halign(emblem_inner, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(emblem_inner, GTK_ALIGN_CENTER);
    gtk_widget_set_hexpand(emblem_inner, TRUE);
    gtk_widget_set_vexpand(emblem_inner, TRUE);
    gtk_widget_set_margin_start(emblem_inner, 10);
    gtk_widget_set_margin_end(emblem_inner, 10);
    gtk_widget_set_margin_top(emblem_inner, 10);
    gtk_widget_set_margin_bottom(emblem_inner, 10);

    GtkWidget *ico = gtk_image_new_from_icon_name("changes-prevent-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(ico), 22);
    gtk_widget_set_hexpand(ico, TRUE);
    gtk_widget_set_halign(ico, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(ico, GTK_ALIGN_CENTER);
    ui->emblem_icon = GTK_IMAGE(ico);

    gtk_box_append(GTK_BOX(emblem_inner), ico);
    gtk_box_append(GTK_BOX(emblem_outer), emblem_inner);

    /* Pill row */
    GtkWidget *pills = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_halign(pills, GTK_ALIGN_CENTER);

    GtkWidget *target_chip = gtk_label_new("");
    gtk_widget_add_css_class(target_chip, "target-chip");
    gtk_widget_set_visible(target_chip, FALSE);
    ui->target_chip = GTK_LABEL(target_chip);

    GtkWidget *cause_pill = gtk_label_new("Blocked");
    gtk_widget_add_css_class(cause_pill, "cause-pill");
    ui->cause_pill = GTK_LABEL(cause_pill);

    gtk_box_append(GTK_BOX(pills), target_chip);
    gtk_box_append(GTK_BOX(pills), cause_pill);

    /* Headline & detail */
    GtkWidget *hl = gtk_label_new("This window is blocked.");
    gtk_widget_add_css_class(hl, "headline");
    gtk_label_set_wrap(GTK_LABEL(hl), TRUE);
    gtk_label_set_justify(GTK_LABEL(hl), GTK_JUSTIFY_CENTER);
    ui->headline = GTK_LABEL(hl);

    GtkWidget *dt = gtk_label_new("");
    gtk_widget_add_css_class(dt, "detail");
    gtk_label_set_wrap(GTK_LABEL(dt), TRUE);
    gtk_label_set_max_width_chars(GTK_LABEL(dt), 46);
    gtk_label_set_justify(GTK_LABEL(dt), GTK_JUSTIFY_CENTER);
    gtk_widget_set_visible(dt, FALSE);
    ui->detail = GTK_LABEL(dt);

    /* Countdown panel */
    GtkWidget *cd_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(cd_box, "inset-box");
    gtk_widget_set_visible(cd_box, FALSE);

    GtkWidget *cd_lbl = gtk_label_new("");
    gtk_widget_add_css_class(cd_lbl, "countdown");
    ui->countdown_label = GTK_LABEL(cd_lbl);

    GtkWidget *cd_bar = gtk_progress_bar_new();
    gtk_widget_add_css_class(cd_bar, "lockin-meter");
    ui->countdown_bar = GTK_PROGRESS_BAR(cd_bar);

    GtkWidget *cd_cap = gtk_label_new("Wait here to continue, or leave now.");
    gtk_widget_add_css_class(cd_cap, "countdown-caption");

    gtk_box_append(GTK_BOX(cd_box), cd_lbl);
    gtk_box_append(GTK_BOX(cd_box), cd_bar);
    gtk_box_append(GTK_BOX(cd_box), cd_cap);
    ui->countdown_box = cd_box;

    /* Cover line note box */
    GtkWidget *note_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(note_box, "note-box");
    gtk_widget_set_visible(note_box, FALSE);

    GtkWidget *note_cap = gtk_label_new("YOUR NOTE");
    gtk_widget_add_css_class(note_cap, "note-caption");
    gtk_widget_set_halign(note_cap, GTK_ALIGN_START);

    GtkWidget *note_lbl = gtk_label_new("");
    gtk_widget_add_css_class(note_lbl, "note-body");
    gtk_label_set_wrap(GTK_LABEL(note_lbl), TRUE);
    gtk_label_set_xalign(GTK_LABEL(note_lbl), 0.0f);
    ui->note_label = GTK_LABEL(note_lbl);

    gtk_box_append(GTK_BOX(note_box), note_cap);
    gtk_box_append(GTK_BOX(note_box), note_lbl);
    ui->note_box = note_box;

    /* Tactile action buttons */
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
    gtk_widget_set_margin_top(actions, 6);

    GtkWidget *close_btn = gtk_button_new_with_label("Close Window");
    gtk_widget_add_css_class(close_btn, "primary");
    g_signal_connect(close_btn, "clicked", G_CALLBACK(on_close_window_clicked), ui);
    ui->close_btn = close_btn;

    GtkWidget *sec_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    gtk_box_set_homogeneous(GTK_BOX(sec_row), TRUE);

    GtkWidget *ask_btn = gtk_button_new_with_label("Ask Buddy");
    gtk_widget_add_css_class(ask_btn, "secondary");
    g_signal_connect(ask_btn, "clicked", G_CALLBACK(on_ask_buddy), ui);
    ui->ask_btn = ask_btn;

    GtkWidget *switch_btn = gtk_button_new_with_label("Switch Workspace");
    gtk_widget_add_css_class(switch_btn, "secondary");
    g_signal_connect(switch_btn, "clicked", G_CALLBACK(on_switch_workspace), ui);
    ui->switch_btn = switch_btn;

    GtkWidget *dismiss_btn = gtk_button_new_with_label("Dismiss");
    gtk_widget_add_css_class(dismiss_btn, "secondary");
    gtk_widget_set_visible(dismiss_btn, FALSE);
    g_signal_connect(dismiss_btn, "clicked", G_CALLBACK(on_dismiss_clicked), ui);
    ui->dismiss_btn = dismiss_btn;

    gtk_box_append(GTK_BOX(sec_row), ask_btn);
    gtk_box_append(GTK_BOX(sec_row), switch_btn);
    gtk_box_append(GTK_BOX(actions), close_btn);
    gtk_box_append(GTK_BOX(actions), sec_row);
    gtk_box_append(GTK_BOX(actions), dismiss_btn);

    /* Footer row + collapsible Rule details */
    GtkWidget *sep = gtk_separator_new(GTK_ORIENTATION_HORIZONTAL);
    gtk_widget_add_css_class(sep, "footer-sep");
    gtk_widget_set_margin_top(sep, 4);

    GtkWidget *footer = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *open_btn = gtk_button_new_with_label("Open Lock-In");
    gtk_widget_add_css_class(open_btn, "quiet");
    gtk_widget_set_halign(open_btn, GTK_ALIGN_START);
    gtk_widget_set_hexpand(open_btn, TRUE);
    g_signal_connect(open_btn, "clicked", G_CALLBACK(on_open_lockin), ui);

    GtkWidget *details_btn = gtk_button_new_with_label("Rule details");
    gtk_widget_add_css_class(details_btn, "quiet");
    gtk_widget_set_halign(details_btn, GTK_ALIGN_END);
    g_signal_connect(details_btn, "clicked", G_CALLBACK(on_toggle_details), ui);

    gtk_box_append(GTK_BOX(footer), open_btn);
    gtk_box_append(GTK_BOX(footer), details_btn);

    GtkWidget *details_lbl = gtk_label_new("");
    gtk_widget_add_css_class(details_lbl, "details-box");
    gtk_label_set_wrap(GTK_LABEL(details_lbl), TRUE);
    gtk_label_set_xalign(GTK_LABEL(details_lbl), 0.0f);
    ui->details_label = GTK_LABEL(details_lbl);

    GtkWidget *revealer = gtk_revealer_new();
    gtk_revealer_set_transition_type(GTK_REVEALER(revealer), GTK_REVEALER_TRANSITION_TYPE_SLIDE_DOWN);
    gtk_revealer_set_reveal_child(GTK_REVEALER(revealer), FALSE);
    gtk_revealer_set_child(GTK_REVEALER(revealer), details_lbl);
    ui->details_revealer = GTK_REVEALER(revealer);

    gtk_box_append(GTK_BOX(card), emblem_outer);
    gtk_box_append(GTK_BOX(card), pills);
    gtk_box_append(GTK_BOX(card), hl);
    gtk_box_append(GTK_BOX(card), dt);
    gtk_box_append(GTK_BOX(card), cd_box);
    gtk_box_append(GTK_BOX(card), note_box);
    gtk_box_append(GTK_BOX(card), actions);
    gtk_box_append(GTK_BOX(card), sep);
    gtk_box_append(GTK_BOX(card), footer);
    gtk_box_append(GTK_BOX(card), revealer);

    GtkWidget *whisper = gtk_label_new(
        "This window is hidden while it's blocked.");
    gtk_widget_add_css_class(whisper, "whisper");

    gtk_box_append(GTK_BOX(center), card);
    gtk_box_append(GTK_BOX(center), whisper);

    gtk_box_append(GTK_BOX(root), top_bar);
    gtk_box_append(GTK_BOX(root), center);
    gtk_window_set_child(ui->window, root);

    ui->clock_timer = g_timeout_add_seconds(30, on_clock_tick, ui);

    g_unix_set_fd_nonblocking(STDIN_FILENO, TRUE, NULL);
    g_unix_fd_add(STDIN_FILENO, G_IO_IN | G_IO_HUP | G_IO_ERR, on_stdin, ui);
}

int main(int argc, char **argv) {
    OverlayUi ui = {0};
    ui.line = g_string_new("");
    GtkApplication *app = gtk_application_new(
        "dev.lockin.overlay",
        G_APPLICATION_NON_UNIQUE | G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &ui);
    int status = g_application_run(G_APPLICATION(app), argc, argv);
    stop_timer(&ui);
    if (ui.clock_timer != 0) {
        g_source_remove(ui.clock_timer);
        ui.clock_timer = 0;
    }
    g_free(ui.window_address);
    g_string_free(ui.line, TRUE);
    g_object_unref(app);
    return status;
}
