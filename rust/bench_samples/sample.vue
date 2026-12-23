<script setup lang="ts">
import { computed, ref } from "vue";

const props = defineProps<{ items: string[] }>();
const query = ref("");
const visible = computed(() => props.items.filter((i) => i.includes(query.value)));
</script>

<template>
  <div class="list" :class="{ empty: !visible.length }">
    <input v-model="query" @keyup.enter="query = ''" />
    <p v-if="visible.length === 0">Nothing here</p>
    <li v-for="(item, i) in visible" :key="i">{{ i + 1 }}: {{ item.toUpperCase() }}</li>
  </div>
</template>

<style scoped>
.list {
  color: #0969da;
  padding: 1rem;
}
</style>
