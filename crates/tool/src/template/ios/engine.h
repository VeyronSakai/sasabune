void game_main(void);
void engine_set_handler(void (*handler)(const char *plugin, const char *payload));
void engine_deliver(const char *plugin, const char *payload);
